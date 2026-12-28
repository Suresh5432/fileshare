use anyhow::Result;
use crypto::keys::{DeviceKeys, wrap_content_key};
use crypto::{KeyBytes, chunk_hash, decrypt_chunk, encrypt_chunk, merkle_root, random_key};
use proto::{
    Bitmap, ChunkIndex, CipherId, DeviceRecord, Entitlement, FileManifest, GroupId, ReceiptEvent,
    RecipientGroup, ShareHeader, ShareId, ShareKind, WireMessage,
};
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
pub use store::{
    Contact, ContactDevice, ContactId, OutboxState, RecipientStatus, TransferEntry, Verification,
};
use store::{OutboxEvent, Store};
use transport::AsyncConnection;
use zeroize::Zeroizing;

pub mod account;
pub mod clipboard;
pub mod contacts;
pub mod directory;
pub mod documents;
pub use envelope;
pub mod link;
pub mod mailbox;
pub mod remote;
pub mod signal;
mod sim;
pub mod watch;
pub use envelope::TrustPolicy;
pub use envelope::manifest::{media_type_for, open_file_manifest, seal_file_manifest};
pub use sim::{SimConfig, SimResult, run_simulation};
pub use watch::{Cancelled, Progress, Watch};

/// Prefix of a device seed sealed by the platform keystore. A stored seed
/// without it was saved unsealed.
const SEALED_SEED_MAGIC: &[u8] = b"sharely-sealed-seed/1\0";

/// The most contacts and devices one recipient group holds.
const MAX_GROUP_MEMBERS: usize = 50;

pub struct ShareEngine {
    store: Store,
}

impl ShareEngine {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self {
            store: Store::open(path)?,
        })
    }

    /// Make a group from devices, as the apps pick them: each device that belongs
    /// to a saved contact makes that contact a member, so the group follows the
    /// devices the contact has later; other devices (this account's own) are kept
    /// by id.
    pub fn create_recipient_group(
        &self,
        name: &str,
        device_ids: &[[u8; 16]],
    ) -> Result<RecipientGroup> {
        anyhow::ensure!(
            device_ids.len() <= MAX_GROUP_MEMBERS,
            "a group can contain at most {MAX_GROUP_MEMBERS} devices"
        );
        let mut unique = HashSet::new();
        anyhow::ensure!(
            device_ids.iter().all(|device_id| unique.insert(*device_id)),
            "group contains duplicate devices"
        );
        let mut contact_ids = Vec::new();
        let mut loose = Vec::new();
        for device_id in device_ids {
            match self.store.contact_for_device(device_id)? {
                Some(contact_id) if !contact_ids.contains(&contact_id) => {
                    contact_ids.push(contact_id)
                }
                Some(_) => {}
                None => {
                    anyhow::ensure!(
                        self.known_device(device_id)?.is_some(),
                        "a group member must be a contact's device or one of this account's"
                    );
                    loose.push(*device_id)
                }
            }
        }
        self.create_contact_group(name, &contact_ids, &loose)
    }

    /// Make a group of saved contacts, plus devices of no contact (this account's
    /// own). Sending reaches each contact's devices as they are at the time.
    pub fn create_contact_group(
        &self,
        name: &str,
        contact_ids: &[[u8; 16]],
        device_ids: &[[u8; 16]],
    ) -> Result<RecipientGroup> {
        anyhow::ensure!(!name.trim().is_empty(), "group name must not be empty");
        anyhow::ensure!(name.len() <= 128, "group name is too long");
        anyhow::ensure!(
            !contact_ids.is_empty() || !device_ids.is_empty(),
            "a group needs at least one member"
        );
        anyhow::ensure!(
            contact_ids.len() + device_ids.len() <= MAX_GROUP_MEMBERS,
            "a group can contain at most {MAX_GROUP_MEMBERS} members"
        );
        let mut unique = HashSet::new();
        anyhow::ensure!(
            contact_ids.iter().all(|id| unique.insert(*id)),
            "group contains duplicate contacts"
        );
        let mut unique = HashSet::new();
        anyhow::ensure!(
            device_ids.iter().all(|id| unique.insert(*id)),
            "group contains duplicate devices"
        );
        let key = random_key();
        let mut id = [0u8; 16];
        id.copy_from_slice(&key[..16]);
        let group = RecipientGroup {
            id,
            name: name.trim().to_string(),
            contact_ids: contact_ids.to_vec(),
            device_ids: device_ids.to_vec(),
        };
        self.store.save_recipient_group(&group)?;
        Ok(group)
    }

    /// Add a finished or failed transfer to this device's history.
    pub fn record_transfer(&self, entry: &TransferEntry) -> Result<i64> {
        self.store.record_transfer(entry)
    }

    /// This device's transfers, newest first.
    pub fn transfer_history(&self, limit: u32) -> Result<Vec<TransferEntry>> {
        self.store.transfer_history(limit)
    }

    pub fn delete_transfer(&self, id: i64) -> Result<bool> {
        self.store.delete_transfer(id)
    }

    pub fn clear_transfer_history(&self) -> Result<()> {
        self.store.clear_transfer_history()
    }

    /// Something small the app keeps between starts.
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.store.setting(key)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.store.set_setting(key, value)
    }

    pub fn list_recipient_groups(&self) -> Result<Vec<RecipientGroup>> {
        self.store.list_recipient_groups()
    }

    pub fn delete_recipient_group(&self, group_id: &GroupId) -> Result<bool> {
        self.store.delete_recipient_group(group_id)
    }

    pub fn save_entitlement(&self, account_id: &str, entitlement: &Entitlement) -> Result<()> {
        self.store.save_entitlement(account_id, entitlement)
    }

    pub fn load_entitlement(&self, account_id: &str) -> Result<Option<Entitlement>> {
        self.store.load_entitlement(account_id)
    }

    /// Load this device's keys, or create and persist them on first run, with the
    /// seed kept unsealed in the store. Apps use `load_or_create_sealed_identity`;
    /// this is for tools and tests. `seal` and `unseal` wrap what is stored.
    pub fn load_or_create_identity(
        &self,
        name: &str,
        seal: impl Fn(&[u8]) -> Result<Vec<u8>>,
        unseal: impl Fn(&[u8]) -> Result<Zeroizing<Vec<u8>>>,
    ) -> Result<LocalDevice> {
        if let Some(identity) = self.store.load_identity()? {
            anyhow::ensure!(
                !identity.sealed_seed.starts_with(SEALED_SEED_MAGIC),
                "this device's key is sealed by the platform keystore; open it with one"
            );
            let seed = unseal(&identity.sealed_seed)?;
            return self.device_from_seed(&seed, &identity.device_id, identity.device_name);
        }
        let keys = DeviceKeys::generate();
        let sealed_seed = seal(&keys.to_seed()[..])?;
        self.save_new_identity(keys, sealed_seed, name)
    }

    /// Be the device with these keys for as long as this engine is open. For an engine in
    /// memory only; the seed is not stored.
    pub fn act_as(&self, keys: DeviceKeys) -> Result<LocalDevice> {
        self.save_new_identity(keys, Vec::new(), "")
    }

    /// Load this device's keys, or create them on first run, with the seed sealed
    /// by the platform keystore (ADR 0003): the store only ever holds the sealed
    /// seed. A seed stored unsealed by an earlier version is sealed now, once.
    pub fn load_or_create_sealed_identity(
        &self,
        name: &str,
        seal: impl Fn(&[u8]) -> Result<Vec<u8>>,
        unseal: impl Fn(&[u8]) -> Result<Zeroizing<Vec<u8>>>,
    ) -> Result<LocalDevice> {
        let seal_marked = |seed: &[u8]| -> Result<Vec<u8>> {
            let sealed = seal(seed)?;
            anyhow::ensure!(
                sealed.as_slice() != seed,
                "the keystore returned the seed unsealed"
            );
            Ok([SEALED_SEED_MAGIC, sealed.as_slice()].concat())
        };
        let Some(identity) = self.store.load_identity()? else {
            let keys = DeviceKeys::generate();
            let sealed_seed = seal_marked(&keys.to_seed()[..])?;
            return self.save_new_identity(keys, sealed_seed, name);
        };
        if let Some(sealed) = identity.sealed_seed.strip_prefix(SEALED_SEED_MAGIC) {
            let seed = unseal(sealed)?;
            return self.device_from_seed(&seed, &identity.device_id, identity.device_name);
        }
        // Stored unsealed before the app used a keystore: seal it in place.
        let seed = Zeroizing::new(identity.sealed_seed.clone());
        let device = self.device_from_seed(&seed, &identity.device_id, identity.device_name)?;
        let sealed_seed = seal_marked(&seed)?;
        anyhow::ensure!(
            *unseal(&sealed_seed[SEALED_SEED_MAGIC.len()..])? == *seed,
            "the keystore did not give back the sealed seed"
        );
        self.store.set_identity_seed(&sealed_seed)?;
        Ok(device)
    }

    fn device_from_seed(
        &self,
        seed: &[u8],
        device_id: &[u8; 16],
        name: String,
    ) -> Result<LocalDevice> {
        let keys = DeviceKeys::from_seed(seed).map_err(|error| anyhow::anyhow!("{error}"))?;
        anyhow::ensure!(
            keys.public().device_id() == *device_id,
            "stored identity does not match its keys"
        );
        Ok(LocalDevice { keys, name })
    }

    fn save_new_identity(
        &self,
        keys: DeviceKeys,
        sealed_seed: Vec<u8>,
        name: &str,
    ) -> Result<LocalDevice> {
        self.store.save_identity(&store::Identity {
            device_id: keys.public().device_id(),
            sealed_seed,
            user_id: None,
            device_name: name.to_owned(),
        })?;
        Ok(LocalDevice {
            keys,
            name: name.to_owned(),
        })
    }

    /// Encrypt-and-hash pass over `source`. Recipients are added and the header is
    /// signed when it is sent (`send_file`). The content key is persisted only wrapped
    /// to this device's own key.
    pub fn create_file_header(
        &self,
        source: &Path,
        chunk_size: u32,
        share_id: ShareId,
        sender: &LocalDevice,
    ) -> Result<PreparedShare> {
        anyhow::ensure!(chunk_size > 0, "chunk size must be greater than zero");
        let data = std::fs::read(source)?;
        let key = Zeroizing::new(random_key());
        let hashes = chunk_hashes(&key, &share_id, &data, chunk_size)?;
        let chunk_count = hashes.len();
        let name = source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let header = ShareHeader {
            id: share_id,
            kind: ShareKind::File,
            manifest: seal_file_manifest(&key, &share_id, &name)?,
            cipher: CipherId::ChaCha20Poly1305,
            chunk_size,
            chunk_count: chunk_count as u32,
            sender: sender.keys.public().device_id(),
            recipients: Vec::new(),
            created_at: now(),
            expires_at: 0,
            signature: Vec::new(),
        };
        let self_wrapped = wrap_content_key(&sender.keys.public().encryption, &key, &share_id)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        self.store.save_share(
            &header,
            "sent",
            &self_wrapped,
            source.to_string_lossy().as_ref(),
        )?;
        self.store.save_chunk_hashes(&share_id, &hashes)?;
        Ok(PreparedShare {
            header,
            hashes,
            key,
        })
    }

    /// The share `share_id` as this device prepared it before, if `source` still
    /// holds the same content: its header, chunk hashes and content key. Sending it
    /// again, over any route, lets a receiver keep the chunks it already has.
    pub fn existing_file_share(
        &self,
        share_id: &ShareId,
        source: &Path,
        me: &LocalDevice,
    ) -> Result<Option<PreparedShare>> {
        let Some(stored) = self.store.load_share(share_id)? else {
            return Ok(None);
        };
        if stored.role != "sent"
            || stored.source_ref.as_deref() != Some(source.to_string_lossy().as_ref())
            || stored.header.kind != ShareKind::File
        {
            return Ok(None);
        }
        let Some(saved) = self.store.load_chunk_hashes(share_id)? else {
            return Ok(None);
        };
        let Ok(key) = me.keys.unwrap_content_key(&stored.sealed_key, share_id) else {
            return Ok(None);
        };
        let data = std::fs::read(source)?;
        let hashes = chunk_hashes(&key, share_id, &data, stored.header.chunk_size)?;
        if hashes != saved || hashes.len() != stored.header.chunk_count as usize {
            return Ok(None);
        }
        Ok(Some(PreparedShare {
            header: stored.header,
            hashes,
            key,
        }))
    }

    /// `existing_file_share` if there is one with this chunk size, otherwise a new
    /// share (`create_file_header`). A changed file always gets a new content key,
    /// so a receiver never mixes chunks of the old and new content.
    pub fn file_share(
        &self,
        source: &Path,
        chunk_size: u32,
        share_id: ShareId,
        me: &LocalDevice,
    ) -> Result<PreparedShare> {
        match self.existing_file_share(&share_id, source, me)? {
            Some(prepared) if prepared.header.chunk_size == chunk_size => Ok(prepared),
            _ => self.create_file_header(source, chunk_size, share_id, me),
        }
    }

    /// Record `header` as being received into `output` and return the chunks
    /// already held there, whichever route brought them (LAN, internet or
    /// mailbox). Held chunks count only if this device received the same share
    /// before (same content key and chunk layout) into the same file, and that
    /// file is still there; otherwise the share starts over. The second value
    /// says whether anything is reused, so the caller knows not to truncate.
    pub(crate) fn begin_receive(
        &self,
        header: &ShareHeader,
        key: &KeyBytes,
        me: &LocalDevice,
        output: &Path,
    ) -> Result<(Bitmap, bool)> {
        let output_ref = output.to_string_lossy();
        let same_share = match self.store.load_share(&header.id)? {
            Some(stored) => {
                stored.role == "received"
                    && stored.source_ref.as_deref() == Some(output_ref.as_ref())
                    && stored.header.chunk_count == header.chunk_count
                    && stored.header.chunk_size == header.chunk_size
                    && me
                        .keys
                        .unwrap_content_key(&stored.sealed_key, &header.id)
                        .is_ok_and(|held| held.as_slice() == key.as_slice())
            }
            None => false,
        };
        let resuming = same_share && output.is_file();
        if !resuming {
            self.store.reset_bitmap(&header.id)?;
        }
        let my_wrapped_key = envelope::wrapped_key_for(header, &me.keys.public().device_id())?;
        self.store
            .save_share(header, "received", my_wrapped_key, output_ref.as_ref())?;
        let bitmap = self.resume_bitmap_for(&header.id, header.chunk_count)?;
        Ok((bitmap, resuming))
    }

    pub fn resume_bitmap(&self, share_id: &ShareId) -> Result<Bitmap> {
        Ok(self
            .store
            .load_bitmap(share_id)?
            .unwrap_or_else(|| Bitmap::new(0)))
    }

    pub fn resume_bitmap_for(&self, share_id: &ShareId, chunk_count: u32) -> Result<Bitmap> {
        Ok(self
            .store
            .load_bitmap(share_id)?
            .unwrap_or_else(|| Bitmap::new(chunk_count)))
    }

    pub fn mark_chunk_received(
        &self,
        share_id: &ShareId,
        index: u32,
        chunk_count: u32,
    ) -> Result<()> {
        let mut bitmap = self
            .store
            .load_bitmap(share_id)?
            .unwrap_or_else(|| Bitmap::new(chunk_count));
        bitmap.set(index);
        self.store.save_bitmap(share_id, &bitmap)
    }

    /// Send a prepared share to the device on the other end of `connection`.
    /// Returns the receiving device once it has returned a valid signed receipt.
    pub async fn send_file<C: AsyncConnection>(
        &self,
        connection: &mut C,
        source: &Path,
        prepared: &PreparedShare,
        me: &LocalDevice,
        trust: &TrustPolicy,
    ) -> Result<DeviceRecord> {
        self.send_file_watched(connection, source, prepared, me, trust, &Watch::default())
            .await
    }

    /// Like `send_file`, reporting to `watch` the chunks the receiver holds or was sent,
    /// and stopping at the next chunk once it is cancelled.
    pub async fn send_file_watched<C: AsyncConnection>(
        &self,
        connection: &mut C,
        source: &Path,
        prepared: &PreparedShare,
        me: &LocalDevice,
        trust: &TrustPolicy,
        watch: &Watch,
    ) -> Result<DeviceRecord> {
        let hashes = &prepared.hashes;
        let header = prepared.header.clone();
        anyhow::ensure!(header.kind == ShareKind::File, "share is not a file");
        anyhow::ensure!(header.chunk_size > 0, "invalid chunk size");
        anyhow::ensure!(header.chunk_count <= 1_000_000, "too many chunks");
        anyhow::ensure!(
            header.chunk_size <= 16 * 1024 * 1024 - 64,
            "chunk size exceeds the transport frame limit"
        );
        anyhow::ensure!(
            header.chunk_count as usize == hashes.len(),
            "chunk hash count mismatch"
        );

        let data = std::fs::read(source)?;
        anyhow::ensure!(
            data.chunks(header.chunk_size as usize).len() == header.chunk_count as usize,
            "source size changed since the share was prepared"
        );

        connection
            .send(&WireMessage::Identify {
                device: me.record(),
            })
            .await?;
        let peer_record = match connection.receive().await? {
            Some(WireMessage::Identify { device }) => device,
            message => anyhow::bail!("expected Identify, received {message:?}"),
        };
        let peer = envelope::public_keys(&peer_record)?;
        check_transport_identity(connection, &peer_record)?;
        trust.check(&peer)?;

        // From here on the attempt is recorded against this recipient.
        let share_id = header.id;
        let recipient = peer_record.device_id;
        self.store
            .apply_outbox_event(&share_id, &recipient, OutboxEvent::Connect, None)?;
        match self
            .deliver(connection, &data, prepared, header, me, &peer, watch)
            .await
        {
            Ok(receipt) => {
                self.store.apply_outbox_event(
                    &share_id,
                    &recipient,
                    OutboxEvent::Receipt,
                    Some(&receipt),
                )?;
                Ok(peer_record)
            }
            Err(error) => {
                if let Some(Declined(reason)) = error.downcast_ref::<Declined>() {
                    self.store.apply_outbox_event(
                        &share_id,
                        &recipient,
                        OutboxEvent::Fail(format!("declined: {reason}")),
                        None,
                    )?;
                } else {
                    // Retryable: back to queued, keeping the reason for the user.
                    let state = self.store.apply_outbox_event(
                        &share_id,
                        &recipient,
                        OutboxEvent::Backoff,
                        None,
                    )?;
                    if state == OutboxState::AwaitingReceipt {
                        self.store.apply_outbox_event(
                            &share_id,
                            &recipient,
                            OutboxEvent::Retry,
                            None,
                        )?;
                    }
                    self.store
                        .set_outbox_reason(&share_id, &recipient, &format!("{error:#}"))?;
                }
                Err(error)
            }
        }
    }

    /// The part of a send that happens once the recipient is known and trusted.
    /// Returns the recipient's signed `Downloaded` receipt.
    #[allow(clippy::too_many_arguments)]
    async fn deliver<C: AsyncConnection>(
        &self,
        connection: &mut C,
        data: &[u8],
        prepared: &PreparedShare,
        mut header: ShareHeader,
        me: &LocalDevice,
        peer: &crypto::keys::DevicePublicKeys,
        watch: &Watch,
    ) -> Result<proto::SignedReceipt> {
        let hashes = &prepared.hashes;
        let peer_id = peer.device_id();
        envelope::seal_header(&mut header, &me.keys, &[*peer], &prepared.key)?;

        connection
            .send(&WireMessage::Offer {
                header: header.clone(),
            })
            .await?;
        let have = match connection.receive().await? {
            Some(WireMessage::Accept { share_id, have }) if share_id == header.id => have,
            Some(WireMessage::Decline { share_id, reason }) if share_id == header.id => {
                return Err(Declined(reason).into());
            }
            message => anyhow::bail!("expected matching Accept, received {message:?}"),
        };
        self.store
            .apply_outbox_event(&header.id, &peer_id, OutboxEvent::Send, None)?;
        let ranges = have.missing_ranges(header.chunk_count);
        connection
            .send(&WireMessage::Want {
                share_id: header.id,
                ranges: ranges.clone(),
            })
            .await?;

        let wanted: u32 = ranges
            .iter()
            .map(|(start, end)| end.saturating_sub(*start))
            .fold(0, u32::saturating_add);
        let mut progress = Progress {
            chunks_done: header.chunk_count.saturating_sub(wanted),
            chunk_count: header.chunk_count,
            chunk_size: header.chunk_size,
        };
        watch.report(progress);
        for (start, end) in ranges {
            anyhow::ensure!(
                start <= end && end <= header.chunk_count,
                "receiver requested an invalid chunk range"
            );
            for index in start..end {
                watch.check()?;
                let offset = index as usize * header.chunk_size as usize;
                let end = offset
                    .saturating_add(header.chunk_size as usize)
                    .min(data.len());
                let chunk = data
                    .get(offset..end)
                    .ok_or_else(|| anyhow::anyhow!("requested chunk is outside the source file"))?;
                let is_last = index + 1 == header.chunk_count;
                let (ciphertext, actual_hash) =
                    encrypt_chunk(&prepared.key, &header.id, index, is_last, chunk)
                        .map_err(anyhow::Error::msg)?;
                anyhow::ensure!(
                    hashes.get(index as usize) == Some(&actual_hash),
                    "source changed while preparing share"
                );
                connection
                    .send(&WireMessage::ChunkData {
                        share_id: header.id,
                        index,
                        ciphertext,
                    })
                    .await?;
                progress.chunks_done += 1;
                watch.report(progress);
            }
        }

        let mut index = ChunkIndex {
            share_id: header.id,
            chunk_hashes: hashes.to_vec(),
            root_hash: merkle_root(hashes),
            signature: Vec::new(),
        };
        envelope::sign_index(&mut index, &me.keys)?;
        connection
            .send(&WireMessage::Index {
                index: index.clone(),
            })
            .await?;
        self.store.save_index(&header.id, &index)?;
        self.store
            .apply_outbox_event(&header.id, &peer_id, OutboxEvent::AwaitReceipt, None)?;
        match connection.receive().await? {
            Some(WireMessage::Receipt { share_id, signed }) if share_id == header.id => {
                let receipt = envelope::verify_receipt(&signed, &header.id, peer)?;
                match receipt.event {
                    ReceiptEvent::Downloaded => Ok(proto::decode(&signed)?),
                    ReceiptEvent::Declined => Err(Declined("after download".into()).into()),
                    event => anyhow::bail!("receiver reported {event:?}"),
                }
            }
            message => anyhow::bail!("expected matching Receipt, received {message:?}"),
        }
    }

    /// Delivery status of a share for each device it was sent to, with the contact
    /// each device belongs to when there is one.
    pub fn recipient_statuses(&self, share_id: &ShareId) -> Result<Vec<RecipientView>> {
        self.store
            .recipient_statuses(share_id)?
            .into_iter()
            .map(|status| {
                let contact = match self.store.contact_for_device(&status.recipient)? {
                    Some(id) => self.store.load_contact(&id)?,
                    None => None,
                };
                Ok(RecipientView { status, contact })
            })
            .collect()
    }

    /// Receive one share from the device on the other end of `connection`, writing
    /// it to `output`. Resumes with the chunks already held (`begin_receive`).
    pub async fn receive_file<C: AsyncConnection>(
        &self,
        connection: &mut C,
        output: &Path,
        me: &LocalDevice,
        trust: &TrustPolicy,
    ) -> Result<ReceivedShare> {
        self.receive_file_as(connection, |_| Ok(output.to_path_buf()), me, trust)
            .await
    }

    /// Like `receive_file`, with the output chosen once the share's verified
    /// header is known, for example `received_file_name` in a folder, which is
    /// where a mailbox download of the same share goes too.
    pub async fn receive_file_as<C: AsyncConnection>(
        &self,
        connection: &mut C,
        output_for: impl FnOnce(&ShareHeader) -> Result<std::path::PathBuf>,
        me: &LocalDevice,
        trust: &TrustPolicy,
    ) -> Result<ReceivedShare> {
        self.receive_file_watched(connection, output_for, me, trust, &Watch::default())
            .await
    }

    /// Like `receive_file_as`, reporting progress to `watch` and stopping with
    /// `Cancelled` at the next chunk once it is cancelled. The chunks already
    /// written are kept for the next attempt.
    pub async fn receive_file_watched<C: AsyncConnection>(
        &self,
        connection: &mut C,
        output_for: impl FnOnce(&ShareHeader) -> Result<std::path::PathBuf>,
        me: &LocalDevice,
        trust: &TrustPolicy,
        watch: &Watch,
    ) -> Result<ReceivedShare> {
        watch.check()?;
        let offer = read_offer(connection, me, trust).await?;
        self.receive_offered(connection, offer, output_for, me, watch)
            .await
    }

    /// Accept a share that `read_offer` read, and receive it as `receive_file_watched`
    /// does.
    pub async fn receive_offered<C: AsyncConnection>(
        &self,
        connection: &mut C,
        offer: OfferedShare,
        output_for: impl FnOnce(&ShareHeader) -> Result<std::path::PathBuf>,
        me: &LocalDevice,
        watch: &Watch,
    ) -> Result<ReceivedShare> {
        let OfferedShare {
            header,
            sender: sender_record,
            manifest,
            key,
        } = offer;
        let sender = envelope::public_keys(&sender_record)?;
        let output = output_for(&header)?;
        let output = output.as_path();
        let (bitmap, resuming) = self.begin_receive(&header, &key, me, output)?;
        let missing_ranges = bitmap.missing_ranges(header.chunk_count);
        let missing: u32 = missing_ranges.iter().map(|&(start, end)| end - start).sum();
        let mut progress = Progress {
            chunks_done: header.chunk_count - missing,
            chunk_count: header.chunk_count,
            chunk_size: header.chunk_size,
        };
        watch.report(progress);
        connection
            .send(&WireMessage::Accept {
                share_id: header.id,
                have: bitmap,
            })
            .await?;
        match connection.receive().await? {
            Some(WireMessage::Want { share_id, ranges })
                if share_id == header.id && ranges == missing_ranges => {}
            message => anyhow::bail!("expected matching Want, received {message:?}"),
        }

        let mut requested: HashSet<u32> = missing_ranges
            .iter()
            .flat_map(|&(start, end)| start..end)
            .collect();
        let mut received_hashes = HashMap::with_capacity(requested.len());
        let mut output_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(!resuming)
            .open(output)?;
        while !requested.is_empty() {
            watch.check()?;
            let (share_id, index, ciphertext) = match connection.receive().await? {
                Some(WireMessage::ChunkData {
                    share_id,
                    index,
                    ciphertext,
                }) => (share_id, index, ciphertext),
                message => anyhow::bail!("expected ChunkData, received {message:?}"),
            };
            anyhow::ensure!(share_id == header.id, "chunk belongs to another share");
            anyhow::ensure!(
                requested.remove(&index),
                "sender provided an unrequested or duplicate chunk"
            );
            anyhow::ensure!(
                ciphertext.len() <= header.chunk_size as usize + 16,
                "ciphertext exceeds the declared chunk size"
            );
            let plaintext = decrypt_chunk(
                &key,
                &header.id,
                index,
                index + 1 == header.chunk_count,
                &ciphertext,
            )
            .map_err(anyhow::Error::msg)?;
            anyhow::ensure!(
                index + 1 == header.chunk_count || plaintext.len() == header.chunk_size as usize,
                "non-final chunk has an invalid size"
            );
            anyhow::ensure!(
                plaintext.len() <= header.chunk_size as usize,
                "chunk exceeds the declared chunk size"
            );
            anyhow::ensure!(
                header.chunk_count == 0 || !plaintext.is_empty(),
                "non-empty file has an empty final chunk"
            );
            let offset = u64::from(index) * u64::from(header.chunk_size);
            output_file.seek(SeekFrom::Start(offset))?;
            output_file.write_all(&plaintext)?;
            if index + 1 == header.chunk_count {
                output_file.set_len(offset + plaintext.len() as u64)?;
            }
            received_hashes.insert(index, chunk_hash(&ciphertext));
            // Record the chunk only once its bytes are on disk, so another route
            // can rely on it.
            output_file.sync_data()?;
            self.mark_chunk_received(&header.id, index, header.chunk_count)?;
            progress.chunks_done += 1;
            watch.report(progress);
        }

        let index = match connection.receive().await? {
            Some(WireMessage::Index { index }) => index,
            message => anyhow::bail!("expected Index, received {message:?}"),
        };
        anyhow::ensure!(
            index.share_id == header.id,
            "index belongs to another share"
        );
        envelope::verify_index(&index, &sender)?;
        anyhow::ensure!(
            index.chunk_hashes.len() == header.chunk_count as usize,
            "chunk index count mismatch"
        );
        anyhow::ensure!(
            merkle_root(&index.chunk_hashes) == index.root_hash,
            "chunk index root mismatch"
        );
        for (chunk, hash) in received_hashes {
            anyhow::ensure!(
                index.chunk_hashes.get(chunk as usize) == Some(&hash),
                "chunk hash does not match the signed index"
            );
        }
        self.store
            .save_chunk_hashes(&header.id, &index.chunk_hashes)?;
        self.store.save_index(&header.id, &index)?;
        output_file.flush()?;
        connection
            .send(&WireMessage::Receipt {
                share_id: header.id,
                signed: envelope::signed_receipt(
                    &me.keys,
                    header.id,
                    ReceiptEvent::Downloaded,
                    now(),
                )?,
            })
            .await?;
        Ok(ReceivedShare {
            header,
            sender: sender_record,
            manifest,
        })
    }
}

/// A share someone offers, before anything of it is taken.
pub struct OfferedShare {
    pub header: ShareHeader,
    pub sender: DeviceRecord,
    /// The file's name and type, if the sender gave them.
    pub manifest: Option<FileManifest>,
    key: Zeroizing<KeyBytes>,
}

/// Meet the device on the other end of `connection` and read what it offers. Nothing is
/// kept yet: `ShareEngine::receive_offered` takes the share, `decline_offer` refuses it.
pub async fn read_offer<C: AsyncConnection>(
    connection: &mut C,
    me: &LocalDevice,
    trust: &TrustPolicy,
) -> Result<OfferedShare> {
    let sender_record = match connection.receive().await? {
        Some(WireMessage::Identify { device }) => device,
        message => anyhow::bail!("expected Identify, received {message:?}"),
    };
    let sender = envelope::public_keys(&sender_record)?;
    check_transport_identity(connection, &sender_record)?;
    trust.check(&sender)?;
    connection
        .send(&WireMessage::Identify {
            device: me.record(),
        })
        .await?;

    let header = match connection.receive().await? {
        Some(WireMessage::Offer { header }) => header,
        message => anyhow::bail!("expected Offer, received {message:?}"),
    };
    anyhow::ensure!(header.kind == ShareKind::File, "share is not a file");
    anyhow::ensure!(
        header.cipher == CipherId::ChaCha20Poly1305,
        "unsupported chunk cipher"
    );
    anyhow::ensure!(header.chunk_size > 0, "invalid chunk size");
    anyhow::ensure!(header.chunk_count <= 1_000_000, "too many chunks");
    anyhow::ensure!(
        header.chunk_size <= 16 * 1024 * 1024 - 64,
        "chunk size exceeds the transport frame limit"
    );

    let key = envelope::open_header(&header, &me.keys, &sender)?;
    let manifest = open_file_manifest(&header, &key);
    Ok(OfferedShare {
        header,
        sender: sender_record,
        manifest,
        key,
    })
}

/// Tell the sender that the user does not want what it offers.
pub async fn decline_offer<C: AsyncConnection>(
    connection: &mut C,
    offer: &OfferedShare,
) -> Result<()> {
    connection
        .send(&WireMessage::Decline {
            share_id: offer.header.id,
            reason: "the other person said no".into(),
        })
        .await
}

/// Once a share is complete, move it from its share file (`received_file_name`,
/// where every route writes it) to the sender's file name in the same directory:
/// made safe (`link::safe_file_name`) and never over an existing file. Without a
/// manifest the file stays where it is. Returns where the file now is.
pub fn place_received_file(
    output: &Path,
    manifest: Option<&FileManifest>,
) -> Result<std::path::PathBuf> {
    let Some(manifest) = manifest else {
        return Ok(output.to_path_buf());
    };
    let directory = output
        .parent()
        .ok_or_else(|| anyhow::anyhow!("received file has no directory"))?;
    let name = link::safe_file_name(&manifest.name);
    if output
        .file_name()
        .is_some_and(|current| current == name.as_str())
    {
        return Ok(output.to_path_buf());
    }
    let target = link::unused_path(directory, &name);
    std::fs::rename(output, &target)?;
    Ok(target)
}

/// The file name a received share is stored under in its folder, whichever route
/// it arrives by, so a transfer started on one route can finish on another.
pub fn received_file_name(share_id: &ShareId) -> String {
    let hex: String = share_id.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("share-{hex}")
}

/// Each chunk's ciphertext hash under `key`.
fn chunk_hashes(
    key: &KeyBytes,
    share_id: &ShareId,
    data: &[u8],
    chunk_size: u32,
) -> Result<Vec<[u8; 32]>> {
    anyhow::ensure!(chunk_size > 0, "chunk size must be greater than zero");
    let chunk_count = data.chunks(chunk_size as usize).len();
    data.chunks(chunk_size as usize)
        .enumerate()
        .map(|(index, chunk)| {
            let is_last = index + 1 == chunk_count;
            encrypt_chunk(key, share_id, index as u32, is_last, chunk)
                .map(|(_, hash)| hash)
                .map_err(anyhow::Error::msg)
        })
        .collect()
}

/// The receiver declined the share, so retrying will not help.
#[derive(Debug)]
pub struct Declined(pub String);

impl std::fmt::Display for Declined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "receiver declined the share: {}", self.0)
    }
}

impl std::error::Error for Declined {}

/// One recipient's delivery status, with its contact if it has one.
#[derive(Debug, Clone)]
pub struct RecipientView {
    pub status: RecipientStatus,
    pub contact: Option<Contact>,
}

/// This device: its keys and the name it shows to peers.
pub struct LocalDevice {
    pub keys: DeviceKeys,
    pub name: String,
}

impl LocalDevice {
    pub fn record(&self) -> DeviceRecord {
        crypto::chain::device_record(&self.keys, &self.name)
    }

    pub fn fingerprint(&self) -> String {
        envelope::fingerprint(&self.keys.public())
    }
}

/// A file share after its encrypt-and-hash pass, ready to send.
pub struct PreparedShare {
    pub header: ShareHeader,
    pub hashes: Vec<[u8; 32]>,
    pub key: Zeroizing<KeyBytes>,
}

#[derive(Debug, Clone)]
pub struct ReceivedShare {
    pub header: ShareHeader,
    pub sender: DeviceRecord,
    /// The file's name and type from the sender, if the header carries them.
    pub manifest: Option<FileManifest>,
}

/// Runs a blocking `transport::Connection` through the async engine.
pub struct Blocking<C>(pub C);

impl<C: transport::Connection> AsyncConnection for Blocking<C> {
    async fn send(&mut self, message: &WireMessage) -> Result<()> {
        self.0.send(message)
    }

    async fn receive(&mut self) -> Result<Option<WireMessage>> {
        self.0.receive()
    }
}

/// Drive a future to completion on the current thread. Only for futures that never
/// wait on another task, such as the engine over a `Blocking` connection; anything
/// that needs a reactor (Iroh) must run on tokio instead.
/// Refuse a peer whose transport-proven key is not the signing key of the device
/// it identified as. Transports that do not authenticate peers (TCP) skip this;
/// there the transfer's own signatures and key wrapping protect the share.
fn check_transport_identity<C: AsyncConnection>(
    connection: &C,
    device: &DeviceRecord,
) -> Result<()> {
    if let Some(key) = connection.peer_signing_key() {
        anyhow::ensure!(
            key == device.signing_public,
            "the peer's connection key is not the key of the device it claims to be"
        );
    }
    Ok(())
}

pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        std::thread::yield_now();
    }
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

#[cfg(all(test, feature = "iroh-transport"))]
mod iroh_transfer_tests {
    use super::*;
    use anyhow::Context;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use transport::IrohTransport;

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    fn temp_path(label: &str) -> std::path::PathBuf {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("sharely-iroh-{label}-{}-{id}", std::process::id()))
    }

    #[tokio::test]
    async fn core_file_transfer_runs_over_iroh() -> Result<()> {
        let source = temp_path("source");
        let output = temp_path("output");
        let contents: Vec<u8> = (0..8192).map(|index| (index % 251) as u8).collect();
        std::fs::write(&source, &contents)?;

        let sender_engine = ShareEngine::open(":memory:")?;
        let receiver_engine = ShareEngine::open(":memory:")?;
        let id = [42; 16];
        let sender_device = test_device(&sender_engine, "sender")?;
        let receiver_device = test_device(&receiver_engine, "receiver")?;
        let prepared = sender_engine.create_file_header(&source, 1024, id, &sender_device)?;
        let header = prepared.header.clone();

        let receiver = IrohTransport::bind_addr(
            &receiver_device.keys.transport_secret(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        )
        .await?;
        let sender = IrohTransport::bind_addr(
            &sender_device.keys.transport_secret(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        )
        .await?;
        // The endpoint id is the device's signing key.
        assert_eq!(
            receiver.endpoint_addr().id.as_bytes(),
            &receiver_device.keys.public().signing
        );
        let receiver_addr = receiver.endpoint_addr();
        let (release_sender, release_receiver) = tokio::sync::oneshot::channel();

        let transfer = async {
            let send = async {
                let mut connection = sender.connect_addr(receiver_addr).await?;
                let result = sender_engine
                    .send_file(
                        &mut connection,
                        &source,
                        &prepared,
                        &sender_device,
                        &TrustPolicy::Known(vec![receiver_device.keys.public()]),
                    )
                    .await;
                if result.is_ok() {
                    let _ = release_sender.send(());
                }
                result
            };
            let receive = async {
                let mut connection = receiver.accept().await?;
                let result = receiver_engine
                    .receive_file(
                        &mut connection,
                        &output,
                        &receiver_device,
                        &TrustPolicy::Known(vec![sender_device.keys.public()]),
                    )
                    .await?;
                let _ = release_receiver.await;
                Ok::<_, anyhow::Error>(result)
            };
            let (sent, received) = tokio::join!(send, receive);
            if let Err(error) = sent {
                anyhow::bail!(
                    "send transfer failed: {error:#}; receive result: {:?}",
                    received.as_ref().err()
                );
            }
            received.context("receive transfer failed")?;
            Ok::<_, anyhow::Error>(())
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), transfer).await??;

        assert_eq!(std::fs::read(&output)?, contents);
        assert_eq!(header.chunk_count, 8);
        std::fs::remove_file(source)?;
        std::fs::remove_file(output)?;
        Ok(())
    }

    #[tokio::test]
    async fn an_endpoint_with_another_key_cannot_pose_as_a_known_device() -> Result<()> {
        let source = temp_path("impostor-source");
        std::fs::write(&source, b"secret")?;
        let sender_engine = ShareEngine::open(":memory:")?;
        let receiver_engine = ShareEngine::open(":memory:")?;
        let impostor_engine = ShareEngine::open(":memory:")?;
        let sender_device = test_device(&sender_engine, "sender")?;
        let receiver_device = test_device(&receiver_engine, "receiver")?;
        let impostor_device = test_device(&impostor_engine, "impostor")?;
        let prepared = sender_engine.create_file_header(&source, 1024, [7; 16], &sender_device)?;

        // The impostor's endpoint has its own key but identifies as the receiver.
        let impostor = IrohTransport::bind_addr(
            &impostor_device.keys.transport_secret(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        )
        .await?;
        let sender = IrohTransport::bind_addr(
            &sender_device.keys.transport_secret(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        )
        .await?;
        let impostor_addr = impostor.endpoint_addr();
        let pose = async {
            let mut connection = impostor.accept().await?;
            let _ = connection.receive().await?;
            connection
                .send(&WireMessage::Identify {
                    device: receiver_device.record(),
                })
                .await?;
            // Returned so it stays open until the sender has given up.
            Ok::<_, anyhow::Error>(connection)
        };
        let send = async {
            let mut connection = sender.connect_addr(impostor_addr).await?;
            sender_engine
                .send_file(
                    &mut connection,
                    &source,
                    &prepared,
                    &sender_device,
                    &TrustPolicy::Known(vec![receiver_device.keys.public()]),
                )
                .await
        };
        let (sent, posed) = tokio::join!(
            tokio::time::timeout(std::time::Duration::from_secs(10), send),
            pose
        );
        let sent = sent?;
        let _open = posed?;
        let error = sent.expect_err("the impostor must be refused");
        assert!(format!("{error:#}").contains("connection key"), "{error:#}");
        std::fs::remove_file(source)?;
        Ok(())
    }
}

#[cfg(test)]
fn test_device(engine: &ShareEngine, name: &str) -> Result<LocalDevice> {
    engine.load_or_create_identity(
        name,
        |seed| Ok(seed.to_vec()),
        |sealed| Ok(Zeroizing::new(sealed.to_vec())),
    )
}

#[cfg(test)]
mod signed_transfer_tests {
    use super::*;
    use transport::TcpTransport;

    fn temp(label: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "sharely-signed-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ))
    }

    /// Runs one transfer over loopback TCP and returns both sides' results.
    fn transfer(
        sender_trust: TrustPolicy,
        receiver_trust: TrustPolicy,
        sender: &LocalDevice,
        receiver: &LocalDevice,
        label: &str,
    ) -> (
        Result<DeviceRecord>,
        Result<ReceivedShare>,
        Vec<u8>,
        std::path::PathBuf,
        Vec<RecipientView>,
    ) {
        let source = temp(&format!("{label}-src"));
        let output = temp(&format!("{label}-out"));
        let contents: Vec<u8> = (0..5000u32).map(|i| (i % 253) as u8).collect();
        std::fs::write(&source, &contents).unwrap();
        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();

        let (output_ref, server_ref, trust_ref) = (&output, &server, &receiver_trust);
        let (sent, received, statuses) = std::thread::scope(|scope| {
            let receive = scope.spawn(move || {
                let engine = ShareEngine::open(":memory:").unwrap();
                let connection = server_ref.accept().unwrap();
                block_on(engine.receive_file(
                    &mut Blocking(connection),
                    output_ref,
                    receiver,
                    trust_ref,
                ))
            });
            let engine = ShareEngine::open(":memory:").unwrap();
            let prepared = engine
                .create_file_header(&source, 1024, [5; 16], sender)
                .unwrap();
            let connection = transport::TcpConnection::connect(address).unwrap();
            let sent = block_on(engine.send_file(
                &mut Blocking(connection),
                &source,
                &prepared,
                sender,
                &sender_trust,
            ));
            let statuses = engine.recipient_statuses(&[5; 16]).unwrap();
            (sent, receive.join().unwrap(), statuses)
        });
        let _ = std::fs::remove_file(&source);
        (sent, received, contents, output, statuses)
    }

    fn devices() -> (LocalDevice, LocalDevice) {
        let a = test_device(&ShareEngine::open(":memory:").unwrap(), "alice-phone").unwrap();
        let b = test_device(&ShareEngine::open(":memory:").unwrap(), "alice-laptop").unwrap();
        (a, b)
    }

    #[test]
    fn known_devices_complete_a_signed_transfer() {
        let (alice, bob) = devices();
        let (sent, received, contents, output, statuses) = transfer(
            TrustPolicy::Known(vec![bob.keys.public()]),
            TrustPolicy::Known(vec![alice.keys.public()]),
            &alice,
            &bob,
            "known",
        );
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].status.recipient, bob.keys.public().device_id());
        assert_eq!(statuses[0].status.state, OutboxState::Done);
        let receipt = statuses[0].status.receipt.as_ref().expect("receipt kept");
        assert_eq!(receipt.receipt.event, ReceiptEvent::Downloaded);
        assert_eq!(sent.unwrap().device_id, bob.keys.public().device_id());
        let received = received.unwrap();
        assert_eq!(received.sender.device_id, alice.keys.public().device_id());
        assert_eq!(received.header.recipients.len(), 1);
        assert_eq!(std::fs::read(&output).unwrap(), contents);
        let _ = std::fs::remove_file(output);
    }

    #[test]
    fn untrusted_receiver_never_gets_an_offer() {
        let (alice, bob) = devices();
        let stranger = DeviceKeys::generate().public();
        let (sent, received, _, output, statuses) = transfer(
            TrustPolicy::Known(vec![stranger]),
            TrustPolicy::FirstUse,
            &alice,
            &bob,
            "untrusted-receiver",
        );
        assert!(statuses.is_empty(), "an untrusted peer is not a recipient");
        assert!(sent.unwrap_err().to_string().contains("not trusted"));
        assert!(received.is_err());
        let _ = std::fs::remove_file(output);
    }

    #[test]
    fn untrusted_sender_is_refused_before_any_data() {
        let (alice, bob) = devices();
        let stranger = DeviceKeys::generate().public();
        let (sent, received, _, output, _statuses) = transfer(
            TrustPolicy::FirstUse,
            TrustPolicy::Known(vec![stranger]),
            &alice,
            &bob,
            "untrusted-sender",
        );
        assert!(received.unwrap_err().to_string().contains("not trusted"));
        assert!(sent.is_err());
        assert!(!output.exists(), "nothing written for an untrusted sender");
    }

    /// A peer that replies with a fixed script, then hangs up.
    struct Scripted(std::collections::VecDeque<WireMessage>);

    impl AsyncConnection for Scripted {
        async fn send(&mut self, _: &WireMessage) -> Result<()> {
            Ok(())
        }
        async fn receive(&mut self) -> Result<Option<WireMessage>> {
            Ok(self.0.pop_front())
        }
    }

    fn send_scripted(
        replies: impl FnOnce(&LocalDevice) -> Vec<WireMessage>,
    ) -> (Result<DeviceRecord>, Vec<RecipientView>, [u8; 16]) {
        let (alice, bob) = devices();
        let engine = ShareEngine::open(":memory:").unwrap();
        let source = temp("scripted-src");
        std::fs::write(&source, b"hello").unwrap();
        let prepared = engine
            .create_file_header(&source, 1024, [6; 16], &alice)
            .unwrap();
        let mut connection = Scripted(replies(&bob).into());
        let sent = block_on(engine.send_file(
            &mut connection,
            &source,
            &prepared,
            &alice,
            &TrustPolicy::FirstUse,
        ));
        let _ = std::fs::remove_file(source);
        (
            sent,
            engine.recipient_statuses(&[6; 16]).unwrap(),
            bob.keys.public().device_id(),
        )
    }

    #[test]
    fn a_declined_share_is_recorded_as_failed() {
        let (sent, statuses, bob) = send_scripted(|bob| {
            vec![
                WireMessage::Identify {
                    device: bob.record(),
                },
                WireMessage::Decline {
                    share_id: [6; 16],
                    reason: "no space".into(),
                },
            ]
        });
        assert!(sent.unwrap_err().to_string().contains("no space"));
        assert_eq!(statuses[0].status.recipient, bob);
        assert_eq!(statuses[0].status.state, OutboxState::Failed);
        assert_eq!(
            statuses[0].status.reason.as_deref(),
            Some("declined: no space")
        );
    }

    #[test]
    fn a_dropped_connection_leaves_the_recipient_queued_for_retry() {
        let (sent, statuses, _) = send_scripted(|bob| {
            vec![WireMessage::Identify {
                device: bob.record(),
            }]
        });
        assert!(sent.is_err());
        assert_eq!(statuses[0].status.state, OutboxState::Queued);
        assert!(
            statuses[0]
                .status
                .reason
                .as_deref()
                .unwrap()
                .contains("Accept")
        );
    }

    #[test]
    fn identity_survives_reopen() {
        let path = temp("identity.sqlite");
        let _ = std::fs::remove_file(&path);
        let first = test_device(&ShareEngine::open(&path).unwrap(), "laptop").unwrap();
        let second = test_device(&ShareEngine::open(&path).unwrap(), "ignored").unwrap();
        assert_eq!(first.keys.public(), second.keys.public());
        assert_eq!(second.name, "laptop");
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod received_file_tests {
    use super::{media_type_for, place_received_file};
    use proto::FileManifest;

    fn manifest(name: &str) -> FileManifest {
        FileManifest {
            name: name.into(),
            media_type: media_type_for(name).into(),
        }
    }

    #[test]
    fn a_received_file_takes_a_safe_unused_name() {
        let directory = std::env::temp_dir().join(format!("sharely-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let download = |n: u8| {
            let path = directory.join(format!("share-{n:032x}"));
            std::fs::write(&path, [n]).unwrap();
            path
        };

        let first = place_received_file(&download(1), Some(&manifest("Photo.JPG"))).unwrap();
        assert_eq!(first, directory.join("Photo.JPG"));
        let second = place_received_file(&download(2), Some(&manifest("Photo.JPG"))).unwrap();
        assert_eq!(second, directory.join("Photo (1).JPG"));
        assert_eq!(std::fs::read(&first).unwrap(), [1], "not overwritten");

        // A name cannot leave the directory or hide.
        let escaped =
            place_received_file(&download(3), Some(&manifest("../../etc/passwd"))).unwrap();
        assert_eq!(escaped.parent().unwrap(), directory);
        let hidden = place_received_file(&download(4), Some(&manifest(".bashrc"))).unwrap();
        assert_eq!(hidden, directory.join("bashrc"));
        let empty = place_received_file(&download(5), Some(&manifest(""))).unwrap();
        assert_eq!(empty, directory.join("shared-file"));

        // No manifest: the file stays as it is.
        let plain = download(6);
        assert_eq!(place_received_file(&plain, None).unwrap(), plain);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn types_follow_the_extension() {
        assert_eq!(media_type_for("Photo.JPG"), "image/jpeg");
        assert_eq!(media_type_for("notes.txt"), "text/plain");
        assert_eq!(media_type_for("archive.tar.gz"), "application/octet-stream");
        assert_eq!(media_type_for("README"), "application/octet-stream");
    }
}
