//! Sending and receiving a file through the server mailbox (ADR 0010).
//!
//! This module has no network code. The caller passes closures that talk to the
//! server, so the same logic runs over HTTP in the apps and over a map in tests.
//!
//! What protects the content:
//!
//! - The header is sealed to the recipients' keys and signed by the sending device.
//!   A receiver accepts a share only from a device it already knows (one of its own
//!   account's devices or a saved contact's), so there is no trust on first use.
//! - Each chunk is authenticated by its AEAD tag, with the share id, chunk index and
//!   last-chunk flag in the associated data, and the chunk count is fixed by the
//!   signed header. The server holds no key, so it cannot forge, reorder, swap or
//!   truncate chunks; it can only withhold them.

use crate::watch::{Progress, Watch};
use anyhow::{Context, Result, ensure};
use crypto::keys::DevicePublicKeys;
use crypto::{decrypt_chunk, encrypt_chunk};
use proto::{CipherId, DeviceId, DeviceRecord, ShareHeader, ShareId, ShareKind};
use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use crate::{LocalDevice, ReceivedShare, ShareEngine, TrustPolicy, envelope};
pub use store::BackgroundSend;

/// Where a staged background send keeps chunk `index`'s ciphertext.
pub fn background_chunk_path(stage_dir: &str, index: u32) -> std::path::PathBuf {
    Path::new(stage_dir).join(format!("{index}.chunk"))
}

/// The largest chunk the server stores, less the AEAD tag and some headroom.
const MAX_CHUNK_SIZE: u32 = 16 * 1024 * 1024 - 64;
const MAX_CHUNKS: u32 = 1_000_000;

/// A share uploaded to the mailbox.
#[derive(Debug, Clone)]
pub struct MailboxShare {
    /// The sealed, signed header the server holds.
    pub header: ShareHeader,
    /// Total ciphertext bytes uploaded.
    pub size_bytes: u64,
}

impl ShareEngine {
    /// Encrypt `source` for `recipients` and upload it: `create` registers the
    /// sealed header and total ciphertext size, `upload` stores each chunk, and
    /// `complete` makes the share visible to the recipients.
    #[allow(clippy::too_many_arguments)]
    pub fn send_via_mailbox(
        &self,
        source: &Path,
        chunk_size: u32,
        share_id: ShareId,
        me: &LocalDevice,
        recipients: &[DevicePublicKeys],
        create: impl FnOnce(&ShareHeader, u64) -> Result<()>,
        upload: impl FnMut(u32, &[u8]) -> Result<()>,
        complete: impl FnOnce() -> Result<()>,
    ) -> Result<MailboxShare> {
        ensure!(
            chunk_size > 0 && chunk_size <= MAX_CHUNK_SIZE,
            "chunk size must be between 1 byte and 16 MiB"
        );
        ensure!(
            !recipients.is_empty(),
            "a share needs at least one recipient"
        );
        let prepared = self.create_file_header(source, chunk_size, share_id, me)?;
        self.send_prepared_via_mailbox(source, &prepared, me, recipients, create, upload, complete)
    }

    /// Upload a share this device already prepared, keeping its id and content
    /// key, for example one a LAN transfer did not finish. A recipient that holds
    /// some chunks from the other route fetches only the rest
    /// (`receive_via_mailbox`). See `existing_file_share`.
    #[allow(clippy::too_many_arguments)]
    pub fn send_prepared_via_mailbox(
        &self,
        source: &Path,
        prepared: &crate::PreparedShare,
        me: &LocalDevice,
        recipients: &[DevicePublicKeys],
        create: impl FnOnce(&ShareHeader, u64) -> Result<()>,
        mut upload: impl FnMut(u32, &[u8]) -> Result<()>,
        complete: impl FnOnce() -> Result<()>,
    ) -> Result<MailboxShare> {
        ensure!(
            !recipients.is_empty(),
            "a share needs at least one recipient"
        );
        let share = self.encrypt_for_mailbox(
            source,
            prepared,
            me,
            recipients,
            create,
            |index, ciphertext| {
                upload(index, ciphertext).with_context(|| format!("upload chunk {index}"))
            },
        )?;
        complete()?;
        Ok(share)
    }

    /// Encrypt `source` for `recipients` for the mailbox and stage each chunk's
    /// ciphertext as a file in a new folder under `stage_root` (an app cache
    /// folder), for a platform background-transfer service to upload after the app
    /// is suspended. The send is recorded so it survives a restart; nothing is
    /// sent to the server here. See `background_chunk_path`.
    pub fn stage_background_send(
        &self,
        source: &Path,
        chunk_size: u32,
        me: &LocalDevice,
        recipients: &[DevicePublicKeys],
        peer_name: Option<&str>,
        stage_root: &Path,
    ) -> Result<BackgroundSend> {
        let mut share_id = ShareId::default();
        share_id.copy_from_slice(&crypto::random_key()[..16]);
        let file_name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        ensure!(
            chunk_size > 0 && chunk_size <= MAX_CHUNK_SIZE,
            "chunk size must be between 1 byte and 16 MiB"
        );
        ensure!(
            !recipients.is_empty(),
            "a share needs at least one recipient"
        );
        let stage_dir = stage_root.join(format!(
            "sharely-send-{}",
            share_id
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ));
        std::fs::create_dir_all(&stage_dir)
            .with_context(|| format!("create {}", stage_dir.display()))?;
        let stage_text = stage_dir
            .to_str()
            .context("the staging folder path is not valid UTF-8")?
            .to_owned();
        let staged = self
            .create_file_header(source, chunk_size, share_id, me)
            .and_then(|prepared| {
                self.encrypt_for_mailbox(
                    source,
                    &prepared,
                    me,
                    recipients,
                    |_, _| Ok(()),
                    |index, ciphertext| {
                        let path = background_chunk_path(&stage_text, index);
                        std::fs::write(&path, ciphertext)
                            .with_context(|| format!("stage chunk {index}"))
                    },
                )
            });
        let share = match staged.and_then(|share| {
            self.store.save_background_send(
                &share.header,
                share.size_bytes,
                &stage_text,
                recipients.len() as u32,
                &file_name,
                peer_name,
            )?;
            Ok(share)
        }) {
            Ok(share) => share,
            Err(error) => {
                let _ = std::fs::remove_dir_all(&stage_dir);
                return Err(error);
            }
        };
        Ok(BackgroundSend {
            header: share.header,
            size_bytes: share.size_bytes,
            stage_dir: stage_text,
            recipient_devices: recipients.len() as u32,
            created: false,
            uploaded: Vec::new(),
            file_name,
            peer_name: peer_name.map(str::to_owned),
        })
    }

    /// Background sends not yet completed, oldest first.
    pub fn background_sends(&self) -> Result<Vec<BackgroundSend>> {
        self.store.background_sends()
    }

    /// The server holds the share now.
    pub fn mark_background_send_created(&self, share_id: &ShareId) -> Result<()> {
        self.store.mark_background_send_created(share_id)
    }

    /// Record that a chunk reached the server and delete its staged file. Returns
    /// the send as it now stands, or `None` if there is no such send (it was
    /// completed or cancelled already).
    pub fn mark_background_chunk_uploaded(
        &self,
        share_id: &ShareId,
        index: u32,
    ) -> Result<Option<BackgroundSend>> {
        let Some(send) = self
            .store
            .background_sends()?
            .into_iter()
            .find(|send| send.header.id == *share_id)
        else {
            return Ok(None);
        };
        ensure!(
            index < send.header.chunk_count,
            "chunk index is out of range"
        );
        self.store.mark_background_chunk_uploaded(share_id, index)?;
        let _ = std::fs::remove_file(background_chunk_path(&send.stage_dir, index));
        Ok(self
            .store
            .background_sends()?
            .into_iter()
            .find(|send| send.header.id == *share_id))
    }

    /// Forget a background send and delete its staged chunks, once it is complete
    /// on the server or abandoned. Returns false if there was no such send.
    pub fn finish_background_send(&self, share_id: &ShareId) -> Result<bool> {
        let send = self
            .store
            .background_sends()?
            .into_iter()
            .find(|send| send.header.id == *share_id);
        let removed = self.store.remove_background_send(share_id)?;
        if let Some(send) = send {
            let _ = std::fs::remove_dir_all(&send.stage_dir);
        }
        Ok(removed)
    }

    /// Seal the header to `recipients`, call `before` with it and the total
    /// ciphertext size, then encrypt each chunk and pass it to `each` in order.
    fn encrypt_for_mailbox(
        &self,
        source: &Path,
        prepared: &crate::PreparedShare,
        me: &LocalDevice,
        recipients: &[DevicePublicKeys],
        before: impl FnOnce(&ShareHeader, u64) -> Result<()>,
        mut each: impl FnMut(u32, &[u8]) -> Result<()>,
    ) -> Result<MailboxShare> {
        let chunk_size = prepared.header.chunk_size;
        ensure!(
            chunk_size > 0 && chunk_size <= MAX_CHUNK_SIZE,
            "chunk size must be between 1 byte and 16 MiB"
        );
        ensure!(
            prepared.header.chunk_count <= MAX_CHUNKS,
            "file has too many chunks"
        );
        let mut header = prepared.header.clone();
        envelope::seal_header(&mut header, &me.keys, recipients, &prepared.key)?;

        let data = std::fs::read(source)?;
        let chunks: Vec<&[u8]> = data.chunks(chunk_size as usize).collect();
        ensure!(
            chunks.len() == prepared.hashes.len(),
            "source size changed since the share was prepared"
        );
        let size_bytes = data.len() as u64 + 16 * chunks.len() as u64;
        before(&header, size_bytes)?;
        for (index, chunk) in chunks.iter().enumerate() {
            let index = index as u32;
            let is_last = index + 1 == header.chunk_count;
            let (ciphertext, hash) =
                encrypt_chunk(&prepared.key, &header.id, index, is_last, chunk)
                    .map_err(anyhow::Error::msg)?;
            ensure!(
                prepared.hashes.get(index as usize) == Some(&hash),
                "source changed while uploading the share"
            );
            each(index, &ciphertext)?;
        }
        Ok(MailboxShare { header, size_bytes })
    }

    /// Download a mailbox share to `output`. `fetch` returns chunk `index`'s
    /// ciphertext. The share must come from a device this one knows; see
    /// `known_device`. Fetches only the chunks not already held in `output`,
    /// whether they came from an earlier mailbox download or a LAN or internet
    /// transfer of the same share (`begin_receive`).
    pub fn receive_via_mailbox(
        &self,
        header: &ShareHeader,
        output: &Path,
        me: &LocalDevice,
        fetch: impl FnMut(u32) -> Result<Vec<u8>>,
    ) -> Result<ReceivedShare> {
        self.receive_via_mailbox_watched(header, output, me, fetch, &Watch::default())
    }

    /// Like `receive_via_mailbox`, reporting progress to `watch` and stopping
    /// with `Cancelled` before the next chunk once it is cancelled. The chunks
    /// already written are kept for the next attempt.
    pub fn receive_via_mailbox_watched(
        &self,
        header: &ShareHeader,
        output: &Path,
        me: &LocalDevice,
        fetch: impl FnMut(u32) -> Result<Vec<u8>>,
        watch: &Watch,
    ) -> Result<ReceivedShare> {
        self.receive_via_mailbox_from(None, header, output, me, fetch, watch)
    }

    /// Like `receive_via_mailbox_watched`, also from `author`, a device that this one does
    /// not know but whose account the caller has verified.
    pub fn receive_via_mailbox_from(
        &self,
        author: Option<DeviceRecord>,
        header: &ShareHeader,
        output: &Path,
        me: &LocalDevice,
        mut fetch: impl FnMut(u32) -> Result<Vec<u8>>,
        watch: &Watch,
    ) -> Result<ReceivedShare> {
        watch.check()?;
        ensure!(header.kind == ShareKind::File, "share is not a file");
        ensure!(
            header.cipher == CipherId::ChaCha20Poly1305,
            "unsupported chunk cipher"
        );
        ensure!(
            header.chunk_size > 0 && header.chunk_size <= MAX_CHUNK_SIZE,
            "invalid chunk size"
        );
        ensure!(header.chunk_count <= MAX_CHUNKS, "too many chunks");
        let known = match self.known_device(&header.sender)? {
            None => author.filter(|author| author.device_id == header.sender),
            known => known,
        };
        let sender = known.context(
            "share is from a device that is neither one of this account's nor a contact's",
        )?;
        let key = envelope::open_header(header, &me.keys, &envelope::public_keys(&sender)?)?;
        // Chunks already held from this share, over the mailbox or another route.
        let (bitmap, resuming) = self.begin_receive(header, &key, me, output)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(!resuming)
            .open(output)?;
        let missing_ranges = bitmap.missing_ranges(header.chunk_count);
        let missing: u32 = missing_ranges.iter().map(|&(start, end)| end - start).sum();
        let mut progress = Progress {
            chunks_done: header.chunk_count - missing,
            chunk_count: header.chunk_count,
            chunk_size: header.chunk_size,
        };
        watch.report(progress);
        for (start, end) in missing_ranges {
            for index in start..end {
                watch.check()?;
                let ciphertext = fetch(index).with_context(|| format!("download chunk {index}"))?;
                ensure!(
                    ciphertext.len() <= header.chunk_size as usize + 16,
                    "chunk {index} is larger than the header allows"
                );
                let is_last = index + 1 == header.chunk_count;
                let plaintext = decrypt_chunk(&key, &header.id, index, is_last, &ciphertext)
                    .map_err(|_| anyhow::anyhow!("chunk {index} failed authentication"))?;
                ensure!(
                    is_last || plaintext.len() == header.chunk_size as usize,
                    "chunk {index} has the wrong size"
                );
                ensure!(!plaintext.is_empty(), "chunk {index} is empty");
                file.seek(SeekFrom::Start(
                    u64::from(index) * u64::from(header.chunk_size),
                ))?;
                file.write_all(&plaintext)?;
                if is_last {
                    file.set_len(
                        u64::from(index) * u64::from(header.chunk_size) + plaintext.len() as u64,
                    )?;
                }
                // Record the chunk only once its bytes are on disk.
                file.sync_data()?;
                self.mark_chunk_received(&header.id, index, header.chunk_count)?;
                progress.chunks_done += 1;
                watch.report(progress);
            }
        }
        file.sync_all()?;
        Ok(ReceivedShare {
            header: header.clone(),
            sender,
            manifest: crate::open_file_manifest(header, &key),
        })
    }

    /// A device this one trusts to send it shares: an active device of its own
    /// account, or a non-revoked device of a saved contact.
    pub fn known_device(&self, device_id: &DeviceId) -> Result<Option<DeviceRecord>> {
        if let Some(record) = self
            .own_devices()?
            .and_then(|set| set.active.get(device_id).cloned())
        {
            return Ok(Some(record));
        }
        Ok(self.contact_for_device(device_id)?.and_then(|contact| {
            contact
                .devices
                .into_iter()
                .find(|device| device.record.device_id == *device_id && !device.revoked)
                .map(|device| device.record)
        }))
    }

    /// The keys to seal a share to for a contact: its non-revoked devices.
    pub fn contact_recipients(
        &self,
        contact_id: &crate::ContactId,
    ) -> Result<Vec<DevicePublicKeys>> {
        match self.trust_for_contact(contact_id)? {
            TrustPolicy::Known(devices) => Ok(devices),
            TrustPolicy::FirstUse => unreachable!("contacts always name their devices"),
        }
    }

    /// The keys to seal a share to for this account's other devices.
    pub fn own_other_devices(&self, me: &LocalDevice) -> Result<Vec<DevicePublicKeys>> {
        let set = self.own_devices()?.context("this device has no account")?;
        let my_id = me.keys.public().device_id();
        Ok(set
            .active
            .keys()
            .filter(|device_id| **device_id != my_id)
            .filter_map(|device_id| set.public_keys(device_id))
            .collect())
    }

    /// The keys to seal a share to for a recipient group: the current devices of
    /// each contact in it (so devices a contact added since are included, and
    /// revoked ones left out), and each other device in it that this one still
    /// trusts (see `known_device`), except itself. Contacts removed since the group
    /// was made are no longer in it.
    pub fn group_recipients(
        &self,
        group_id: &proto::GroupId,
        me: &LocalDevice,
    ) -> Result<Vec<DevicePublicKeys>> {
        let group = self
            .store
            .load_recipient_group(group_id)?
            .context("no such group")?;
        let keys = self.group_devices(&group, &me.keys.public().device_id())?;
        ensure!(
            !keys.is_empty(),
            "none of this group's devices can receive shares any more"
        );
        Ok(keys)
    }

    /// The devices a group reaches now, except `except`, without duplicates.
    pub fn group_devices(
        &self,
        group: &proto::RecipientGroup,
        except: &DeviceId,
    ) -> Result<Vec<DevicePublicKeys>> {
        let mut keys: Vec<DevicePublicKeys> = Vec::new();
        let mut add = |device: DevicePublicKeys| {
            let device_id = device.device_id();
            if device_id != *except && !keys.iter().any(|key| key.device_id() == device_id) {
                keys.push(device);
            }
        };
        for contact_id in &group.contact_ids {
            let Ok(contact) = self.contact(contact_id) else {
                continue;
            };
            for device in contact.devices.iter().filter(|device| !device.revoked) {
                add(envelope::public_keys(&device.record)?);
            }
        }
        for device_id in &group.device_ids {
            if let Some(record) = self.known_device(device_id)? {
                add(envelope::public_keys(&record)?);
            }
        }
        Ok(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Verification;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use zeroize::Zeroizing;

    struct Side {
        engine: ShareEngine,
        device: LocalDevice,
        directory: std::path::PathBuf,
    }

    impl Drop for Side {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }

    fn side(name: &str) -> Side {
        // Tests run in parallel and each makes an "alice" and a "bob": every side
        // needs its own folder, or one test's cleanup deletes another's files.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let directory = std::env::temp_dir().join(format!(
            "sharely-mailbox-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let engine = ShareEngine::open(directory.join("client.sqlite")).unwrap();
        let device = engine
            .load_or_create_identity(
                name,
                |seed| Ok(seed.to_vec()),
                |sealed| Ok(Zeroizing::new(sealed.to_vec())),
            )
            .unwrap();
        Side {
            engine,
            device,
            directory,
        }
    }

    fn befriend(a: &Side, b: &Side) {
        a.engine
            .add_device_contact(&b.device.name, b.device.record(), Verification::Fingerprint)
            .unwrap();
        b.engine
            .add_device_contact(&a.device.name, a.device.record(), Verification::Fingerprint)
            .unwrap();
    }

    type Server = RefCell<(Option<(ShareHeader, u64)>, HashMap<u32, Vec<u8>>, bool)>;

    fn send(from: &Side, to: &Side, bytes: &[u8], chunk_size: u32) -> (ShareHeader, Server) {
        let source = from.directory.join("source.bin");
        std::fs::write(&source, bytes).unwrap();
        let server: Server = RefCell::default();
        let recipients = vec![crate::envelope::public_keys(&to.device.record()).unwrap()];
        let share = from
            .engine
            .send_via_mailbox(
                &source,
                chunk_size,
                crypto::random_key()[..16].try_into().unwrap(),
                &from.device,
                &recipients,
                |header, size| {
                    server.borrow_mut().0 = Some((header.clone(), size));
                    Ok(())
                },
                |index, ciphertext| {
                    server.borrow_mut().1.insert(index, ciphertext.to_vec());
                    Ok(())
                },
                || {
                    server.borrow_mut().2 = true;
                    Ok(())
                },
            )
            .unwrap();
        {
            let state = server.borrow();
            let (header, size) = state.0.clone().unwrap();
            assert_eq!(header, share.header);
            assert_eq!(size, share.size_bytes);
            let uploaded: usize = state.1.values().map(Vec::len).sum();
            assert_eq!(uploaded as u64, size);
            assert!(state.2, "completed");
        }
        (share.header, server)
    }

    #[test]
    fn a_group_seals_to_its_contacts_current_devices() {
        let alice = side("alice");
        let bob = side("bob");
        let carol = side("carol");
        befriend(&alice, &bob);
        befriend(&alice, &carol);
        let stranger = side("stranger");
        // A stranger's device, or this one without an account, is nobody's.
        for nobody in [
            stranger.device.record().device_id,
            alice.device.record().device_id,
        ] {
            assert!(
                alice
                    .engine
                    .create_recipient_group("team", &[bob.device.record().device_id, nobody])
                    .is_err()
            );
        }
        let ids = [
            bob.device.record().device_id,
            carol.device.record().device_id,
        ];
        let group = alice.engine.create_recipient_group("team", &ids).unwrap();
        // The devices' contacts are the members, not the devices.
        assert_eq!(group.contact_ids.len(), 2);
        assert!(group.device_ids.is_empty());
        let ids_of = |keys: Vec<DevicePublicKeys>| {
            let mut ids: Vec<_> = keys.iter().map(DevicePublicKeys::device_id).collect();
            ids.sort();
            ids
        };
        let mut expected = vec![
            bob.device.record().device_id,
            carol.device.record().device_id,
        ];
        expected.sort();
        assert_eq!(
            ids_of(
                alice
                    .engine
                    .group_recipients(&group.id, &alice.device)
                    .unwrap()
            ),
            expected
        );

        let carol_contact = alice
            .engine
            .contact_for_device(&carol.device.record().device_id)
            .unwrap()
            .unwrap();
        alice.engine.remove_contact(&carol_contact.id).unwrap();
        assert_eq!(
            ids_of(
                alice
                    .engine
                    .group_recipients(&group.id, &alice.device)
                    .unwrap()
            ),
            vec![bob.device.record().device_id]
        );

        let bob_contact = alice
            .engine
            .contact_for_device(&bob.device.record().device_id)
            .unwrap()
            .unwrap();
        alice.engine.remove_contact(&bob_contact.id).unwrap();
        assert!(
            alice
                .engine
                .group_recipients(&group.id, &alice.device)
                .is_err()
        );
    }

    #[test]
    fn a_contact_receives_the_file_and_resumes_after_a_failure() {
        let alice = side("alice");
        let bob = side("bob");
        befriend(&alice, &bob);
        let bytes: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        let (header, server) = send(&alice, &bob, &bytes, 1024);
        assert_eq!(header.chunk_count, 10);
        let output = bob.directory.join("received.bin");

        // The connection drops after three chunks.
        let fetched = Cell::new(0);
        let error = bob
            .engine
            .receive_via_mailbox(&header, &output, &bob.device, |index| {
                anyhow::ensure!(fetched.get() < 3, "connection lost");
                fetched.set(fetched.get() + 1);
                Ok(server.borrow().1[&index].clone())
            })
            .unwrap_err();
        assert!(
            format!("{error:#}").contains("connection lost"),
            "{error:#}"
        );

        // The retry fetches only the seven chunks it does not have.
        let mut asked = Vec::new();
        let received = bob
            .engine
            .receive_via_mailbox(&header, &output, &bob.device, |index| {
                asked.push(index);
                Ok(server.borrow().1[&index].clone())
            })
            .unwrap();
        assert_eq!(asked, (3..10).collect::<Vec<_>>());
        assert_eq!(received.sender.device_id, alice.device.record().device_id);
        assert_eq!(std::fs::read(&output).unwrap(), bytes);
    }

    #[test]
    fn only_the_recipient_reads_the_file_name() {
        let alice = side("alice");
        let bob = side("bob");
        befriend(&alice, &bob);
        let (header, server) = send(&alice, &bob, b"name me", 4);
        // What the server stores says nothing of the name.
        let stored = proto::encode(&server.borrow().0.clone().unwrap().0).unwrap();
        assert!(!stored.windows(6).any(|window| window == b"source"));
        assert!(crate::open_file_manifest(&header, &crypto::random_key()).is_none());

        let output = bob.directory.join(crate::received_file_name(&header.id));
        let received = bob
            .engine
            .receive_via_mailbox(&header, &output, &bob.device, |index| {
                Ok(server.borrow().1[&index].clone())
            })
            .unwrap();
        let manifest = received.manifest.clone().unwrap();
        assert_eq!(manifest.name, "source.bin");
        assert_eq!(manifest.media_type, "application/octet-stream");
        let saved = crate::place_received_file(&output, Some(&manifest)).unwrap();
        assert_eq!(saved, bob.directory.join("source.bin"));
        assert_eq!(std::fs::read(&saved).unwrap(), b"name me");
        assert!(!output.exists());
    }

    #[test]
    fn a_lost_output_file_is_downloaded_again_in_full() {
        let alice = side("alice-lost");
        let bob = side("bob-lost");
        befriend(&alice, &bob);
        let bytes = vec![7u8; 3000];
        let (header, server) = send(&alice, &bob, &bytes, 1024);
        let output = bob.directory.join("received.bin");
        let fetch = |index: u32| Ok(server.borrow().1[&index].clone());
        bob.engine
            .receive_via_mailbox(&header, &output, &bob.device, fetch)
            .unwrap();
        std::fs::remove_file(&output).unwrap();
        let mut asked = 0;
        bob.engine
            .receive_via_mailbox(&header, &output, &bob.device, |index| {
                asked += 1;
                fetch(index)
            })
            .unwrap();
        assert_eq!(asked, 3);
        assert_eq!(std::fs::read(&output).unwrap(), bytes);
    }

    #[test]
    fn shares_from_strangers_and_altered_chunks_are_refused() {
        let alice = side("alice-x");
        let bob = side("bob-x");
        let mallory = side("mallory-x");
        // Bob knows Alice but not Mallory; Mallory knows Bob.
        befriend(&alice, &bob);
        mallory
            .engine
            .add_device_contact("bob", bob.device.record(), Verification::Fingerprint)
            .unwrap();

        let (header, _) = send(&mallory, &bob, b"hello", 4);
        let error = bob
            .engine
            .receive_via_mailbox(&header, &bob.directory.join("m.bin"), &bob.device, |_| {
                unreachable!("nothing is fetched from a stranger")
            })
            .unwrap_err();
        assert!(error.to_string().contains("neither"), "{error}");

        let (header, server) = send(&alice, &bob, b"hello world", 4);
        // A chunk from another position, a flipped bit, and a header the server
        // changed all fail.
        let swapped = bob.engine.receive_via_mailbox(
            &header,
            &bob.directory.join("a.bin"),
            &bob.device,
            |index| Ok(server.borrow().1[&((index + 1) % 3)].clone()),
        );
        assert!(swapped.is_err());
        let flipped = bob.engine.receive_via_mailbox(
            &header,
            &bob.directory.join("b.bin"),
            &bob.device,
            |index| {
                let mut chunk = server.borrow().1[&index].clone();
                chunk[0] ^= 1;
                Ok(chunk)
            },
        );
        assert!(flipped.is_err());
        let mut altered = header.clone();
        altered.manifest = "other.txt".into();
        let altered = bob.engine.receive_via_mailbox(
            &altered,
            &bob.directory.join("c.bin"),
            &bob.device,
            |index| Ok(server.borrow().1[&index].clone()),
        );
        assert!(altered.is_err());
    }

    // One share over two routes: the receiver keeps what it has from either.

    use crate::{PreparedShare, TrustPolicy, received_file_name};
    use proto::WireMessage;
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

    /// One end of an in-memory connection. The sending end counts the chunks it
    /// sends and can drop the link after `cut_after` of them.
    struct Pipe {
        tx: Option<UnboundedSender<WireMessage>>,
        rx: UnboundedReceiver<WireMessage>,
        chunks: usize,
        cut_after: Option<usize>,
    }

    impl transport::AsyncConnection for Pipe {
        async fn send(&mut self, message: &WireMessage) -> Result<()> {
            if matches!(message, WireMessage::ChunkData { .. }) {
                if self.cut_after == Some(self.chunks) {
                    self.tx = None;
                    anyhow::bail!("link lost");
                }
                self.chunks += 1;
            }
            let tx = self.tx.as_ref().context("link lost")?;
            tx.send(message.clone())
                .map_err(|_| anyhow::anyhow!("link lost"))
        }

        async fn receive(&mut self) -> Result<Option<WireMessage>> {
            Ok(self.rx.recv().await)
        }
    }

    fn pipes(cut_after: Option<usize>) -> (Pipe, Pipe) {
        let (a_tx, a_rx) = unbounded_channel();
        let (b_tx, b_rx) = unbounded_channel();
        let sender = Pipe {
            tx: Some(a_tx),
            rx: b_rx,
            chunks: 0,
            cut_after,
        };
        let receiver = Pipe {
            tx: Some(b_tx),
            rx: a_rx,
            chunks: 0,
            cut_after: None,
        };
        (sender, receiver)
    }

    /// A LAN transfer of `prepared` from `from` to `to`, into `to`'s folder under
    /// the share's file name. Returns whether it completed and the chunks sent.
    fn lan(
        from: &Side,
        to: &Side,
        source: &Path,
        prepared: &PreparedShare,
        cut_after: Option<usize>,
    ) -> (bool, usize) {
        let (mut sending, mut receiving) = pipes(cut_after);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let folder = to.directory.clone();
        let sender_trust = TrustPolicy::Known(vec![to.device.keys.public()]);
        let receiver_trust = TrustPolicy::Known(vec![from.device.keys.public()]);
        let (sent, received) = runtime.block_on(async {
            let send = async {
                let result = from
                    .engine
                    .send_file(&mut sending, source, prepared, &from.device, &sender_trust)
                    .await;
                // Hang up, as a dropped connection would.
                sending.tx = None;
                result
            };
            let receive = to.engine.receive_file_as(
                &mut receiving,
                |header| Ok(folder.join(received_file_name(&header.id))),
                &to.device,
                &receiver_trust,
            );
            tokio::join!(send, receive)
        });
        assert_eq!(sent.is_ok(), received.is_ok(), "{sent:?} / {received:?}");
        (received.is_ok(), sending.chunks)
    }

    fn upload(from: &Side, to: &Side, source: &Path, prepared: &PreparedShare) -> Server {
        let server: Server = RefCell::default();
        let recipients = vec![crate::envelope::public_keys(&to.device.record()).unwrap()];
        from.engine
            .send_prepared_via_mailbox(
                source,
                prepared,
                &from.device,
                &recipients,
                |header, size| {
                    server.borrow_mut().0 = Some((header.clone(), size));
                    Ok(())
                },
                |index, ciphertext| {
                    server.borrow_mut().1.insert(index, ciphertext.to_vec());
                    Ok(())
                },
                || {
                    server.borrow_mut().2 = true;
                    Ok(())
                },
            )
            .unwrap();
        server
    }

    fn download(to: &Side, server: &Server, output: &Path, fail_after: usize) -> Result<Vec<u32>> {
        let header = server.borrow().0.clone().unwrap().0;
        let mut asked = Vec::new();
        to.engine
            .receive_via_mailbox(&header, output, &to.device, |index| {
                anyhow::ensure!(asked.len() < fail_after, "connection lost");
                asked.push(index);
                Ok(server.borrow().1[&index].clone())
            })
            .map(|_| asked)
    }

    fn content(seed: u32) -> Vec<u8> {
        (0..10_000u32).map(|i| ((i + seed) % 251) as u8).collect()
    }

    #[test]
    fn a_lan_transfer_cut_short_finishes_from_the_mailbox() {
        let alice = side("alice");
        let bob = side("bob");
        befriend(&alice, &bob);
        let source = alice.directory.join("photo.jpg");
        let bytes = content(0);
        std::fs::write(&source, &bytes).unwrap();
        let id = [21; 16];
        let prepared = alice
            .engine
            .file_share(&source, 1024, id, &alice.device)
            .unwrap();

        // The phone leaves the network after four of ten chunks.
        assert_eq!(lan(&alice, &bob, &source, &prepared, Some(4)), (false, 4));
        let output = bob.directory.join(received_file_name(&id));
        assert!(output.is_file());

        // The sender puts the same share in the mailbox. The receiver fetches
        // only the six chunks the LAN did not bring.
        let again = alice
            .engine
            .file_share(&source, 1024, id, &alice.device)
            .unwrap();
        assert_eq!(again.key.as_slice(), prepared.key.as_slice(), "same share");
        assert_eq!(again.header, prepared.header);
        let server = upload(&alice, &bob, &source, &again);
        let asked = download(&bob, &server, &output, usize::MAX).unwrap();
        assert_eq!(asked, (4..10).collect::<Vec<_>>());
        assert_eq!(std::fs::read(&output).unwrap(), bytes);
    }

    #[test]
    fn a_mailbox_download_cut_short_finishes_over_the_lan() {
        let alice = side("alice");
        let bob = side("bob");
        befriend(&alice, &bob);
        let source = alice.directory.join("video.mp4");
        let bytes = content(7);
        std::fs::write(&source, &bytes).unwrap();
        let id = [22; 16];
        let prepared = alice
            .engine
            .file_share(&source, 1024, id, &alice.device)
            .unwrap();
        let server = upload(&alice, &bob, &source, &prepared);
        let output = bob.directory.join(received_file_name(&id));

        // Three chunks arrive from the mailbox, then the download fails.
        assert!(download(&bob, &server, &output, 3).is_err());

        // Later the two devices meet on the LAN: only seven chunks cross it.
        let prepared = alice
            .engine
            .existing_file_share(&id, &source, &alice.device)
            .unwrap()
            .expect("the share is kept for the next route");
        assert_eq!(lan(&alice, &bob, &source, &prepared, None), (true, 7));
        assert_eq!(std::fs::read(&output).unwrap(), bytes);
        // Asking the mailbox afterwards fetches nothing.
        assert!(
            download(&bob, &server, &output, usize::MAX)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn held_chunks_are_dropped_when_the_content_or_the_file_changes() {
        let alice = side("alice");
        let bob = side("bob");
        befriend(&alice, &bob);
        let source = alice.directory.join("notes.txt");
        std::fs::write(&source, content(1)).unwrap();

        // A changed file is a new share content under a new key, so the four
        // chunks of the old content are not reused.
        let id = [23; 16];
        let first = alice
            .engine
            .file_share(&source, 1024, id, &alice.device)
            .unwrap();
        assert_eq!(lan(&alice, &bob, &source, &first, Some(4)), (false, 4));
        let changed = content(2);
        std::fs::write(&source, &changed).unwrap();
        assert!(
            alice
                .engine
                .existing_file_share(&id, &source, &alice.device)
                .unwrap()
                .is_none()
        );
        let second = alice
            .engine
            .file_share(&source, 1024, id, &alice.device)
            .unwrap();
        assert_ne!(second.key.as_slice(), first.key.as_slice());
        assert_eq!(lan(&alice, &bob, &source, &second, None), (true, 10));
        let output = bob.directory.join(received_file_name(&id));
        assert_eq!(std::fs::read(&output).unwrap(), changed);

        // Chunks whose file was deleted are fetched again; before, a LAN retry
        // skipped them and left a hole.
        let id = [24; 16];
        let share = alice
            .engine
            .file_share(&source, 1024, id, &alice.device)
            .unwrap();
        assert_eq!(lan(&alice, &bob, &source, &share, Some(5)), (false, 5));
        let output = bob.directory.join(received_file_name(&id));
        std::fs::remove_file(&output).unwrap();
        assert_eq!(lan(&alice, &bob, &source, &share, None), (true, 10));
        assert_eq!(std::fs::read(&output).unwrap(), changed);

        // Another chunk size is another share layout.
        let other = alice
            .engine
            .file_share(&source, 2048, id, &alice.device)
            .unwrap();
        assert_ne!(other.key.as_slice(), share.key.as_slice());
        assert_eq!(other.header.chunk_count, 5);
    }
}
