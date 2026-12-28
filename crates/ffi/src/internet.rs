//! Transfers over the internet, through Iroh.
//!
//! A device's Iroh endpoint key is its signing key, so a connection proves which
//! device is at the other end. The two sides meet through the server:
//!
//! 1. The sender signals the receiver (`RECEIVE_SIGNAL_KIND`, body: the share
//!    id). The app sees it in `receive_signals` and calls
//!    `receive_file_over_internet`.
//! 2. The receiver binds an endpoint, publishes where it can be reached as its
//!    presence, and waits for one connection.
//! 3. The sender polls that presence and connects to the endpoint with the
//!    receiver's key, directly or through the relay.
//!
//! Both ends accept only each other's known devices: own devices from the
//! account chain and contacts' devices. The share stays end-to-end encrypted as
//! on the LAN; Iroh adds an authenticated, encrypted path.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context;
use sharely_core::envelope::public_keys;
use sharely_core::{Cancelled, LocalDevice, TrustPolicy, Watch};
use transport::IrohTransport;

use crate::history::{Draft, TransferRoute};
use crate::{
    ShareSummary, SharelyClient, SharelyError, TransferWatch, device_id_arg, network_error,
    operation_error, receive_share, summary, transfer_error, watch_of,
};

/// The signal kind that asks a device to call `receive_file_over_internet`.
pub const RECEIVE_SIGNAL_KIND: &str = "sharely.receive";
/// Longest wait, either side.
const MAX_WAIT_SECS: u32 = 600;
/// How long a relayed endpoint waits for its home relay before going on.
const RELAY_WAIT: Duration = Duration::from_secs(10);
/// One connection attempt; the sender retries until its deadline.
const CONNECT_ATTEMPT: Duration = Duration::from_secs(15);
/// How long the receiver waits for the sender to hang up after the receipt.
const CLOSE_WAIT: Duration = Duration::from_secs(5);

/// How this device's Iroh endpoint reaches the internet.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum InternetMode {
    /// n0's public relays and address discovery: works across networks and
    /// through most NATs. The relays see that two endpoints talk, not what.
    Relayed,
    /// Direct connections only, from this local address (for example
    /// `0.0.0.0:0`); no relay or discovery service is contacted. Works when the
    /// devices can reach each other's addresses, as in tests or one network.
    Direct { bind_address: String },
}

#[uniffi::export]
impl SharelyClient {
    /// Choose how internet transfers connect. `Relayed` until set.
    pub fn set_internet_mode(&self, mode: InternetMode) -> Result<(), SharelyError> {
        if let InternetMode::Direct { bind_address } = &mode {
            bind_address
                .parse::<SocketAddr>()
                .map_err(|_| SharelyError::Operation("bind address must be ip:port".into()))?;
        }
        *self.internet_mode.lock().map_err(operation_error)? = mode;
        Ok(())
    }

    /// Wait up to `timeout_seconds` (1 to 600) for one share over the internet
    /// from another device of this account or a contact's device, and save it in
    /// `output_directory`. Call it when `receive_signals` returns a signal of kind
    /// `sharely.receive`. This device's presence is published while it waits and
    /// withdrawn afterwards. `watch` reports progress and can stop it, also while it
    /// waits.
    #[uniffi::method(default(watch = None))]
    #[allow(clippy::await_holding_lock)] // See the comment at the transfer.
    pub fn receive_file_over_internet(
        &self,
        output_directory: String,
        timeout_seconds: u32,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<ShareSummary, SharelyError> {
        let watch = watch_of(&watch);
        let watch = &watch.watch;
        self.recorded(
            Draft::receive(TransferRoute::Internet),
            |draft, summary: &ShareSummary| {
                draft.share_id(&summary.share_id);
                draft.peer(&summary.peer_device_id, summary.peer_contact_name.as_ref());
                if !summary.path.is_empty() {
                    draft.saved(&summary.path, &summary.file_name);
                }
            },
            || {
                let timeout = wait_arg(timeout_seconds)?;
                let server = self.server()?;
                self.own_user_id()?;
                let trust = {
                    let engine = self.engine.lock().map_err(operation_error)?;
                    engine
                        .trust_for_known_devices(&self.device)
                        .map_err(operation_error)?
                };
                if matches!(&trust, TrustPolicy::Known(devices) if devices.is_empty()) {
                    return Err(SharelyError::Operation(
                        "no other devices or contacts to receive from".into(),
                    ));
                }
                let mode = self.internet_mode.lock().map_err(operation_error)?.clone();
                let received = runtime()?.block_on(async {
                    let endpoint = bind(&self.device, &mode).await?;
                    if mode == InternetMode::Relayed {
                        unless_cancelled(watch, async {
                            endpoint.wait_online(RELAY_WAIT).await;
                            Ok(())
                        })
                        .await?;
                    }
                    let (relay_url, direct) = endpoint.reachable_at();
                    let direct: Vec<String> =
                        direct.iter().take(16).map(ToString::to_string).collect();
                    let ttl = (timeout.as_secs() as u32 + 60).clamp(30, 3600);
                    server
                        .put_presence(&self.device.keys, relay_url.as_deref(), &direct, ttl)
                        .context("publish presence")?;
                    let accepted = unless_cancelled(watch, async {
                        match tokio::time::timeout(timeout, endpoint.accept()).await {
                            Ok(connection) => connection,
                            Err(_) => anyhow::bail!("no device connected in time"),
                        }
                    })
                    .await;
                    // Not reachable once the wait is over, whatever happened. If this
                    // fails the presence still expires with its TTL.
                    let _ = server.delete_presence(&self.device.keys);
                    let mut connection = match accepted {
                        Ok(connection) => connection,
                        Err(error) => {
                            endpoint.close().await;
                            return Err(error);
                        }
                    };
                    // The engine stays locked for the whole transfer, as on the LAN. The
                    // future runs in `block_on` on this thread and no other task of this
                    // runtime takes the lock, so holding it across awaits cannot deadlock.
                    let received = {
                        let engine = self
                            .engine
                            .lock()
                            .map_err(|_| anyhow::anyhow!("engine lock poisoned"))?;
                        let receiving = async {
                            let offer =
                                sharely_core::read_offer(&mut connection, &self.device, &trust)
                                    .await?;
                            receive_share(
                                &engine,
                                &self.device,
                                PathBuf::from(&output_directory),
                                &mut connection,
                                offer,
                                watch,
                            )
                            .await
                        };
                        unless_cancelled(watch, receiving).await
                    };
                    // The receipt was this side's last message: let the sender read it
                    // and hang up before the endpoint goes.
                    connection.wait_closed(CLOSE_WAIT).await;
                    endpoint.close().await;
                    received
                });
                let (summary, peer) = received.map_err(transfer_error)?;
                self.remember(peer)?;
                Ok(summary)
            },
        )
    }

    /// Send a file over the internet to another device of this account or a
    /// contact's device. Signals it to receive, waits up to `timeout_seconds`
    /// (1 to 600) for it to publish its presence, then connects. Only that device
    /// is accepted at the other end. `watch` reports progress and can stop it, also
    /// while it waits.
    #[uniffi::method(default(watch = None))]
    #[allow(clippy::await_holding_lock)] // See the comment at the transfer.
    pub fn send_file_over_internet(
        &self,
        source_path: String,
        chunk_size: u32,
        device_id: Vec<u8>,
        timeout_seconds: u32,
        watch: Option<Arc<TransferWatch>>,
    ) -> Result<ShareSummary, SharelyError> {
        let watch = watch_of(&watch);
        let watch = &watch.watch;
        self.recorded(
            Draft::send(
                TransferRoute::Internet,
                &source_path,
                self.device_contact_name(&device_id),
            ),
            |draft, summary: &ShareSummary| {
                draft.share_id(&summary.share_id);
                draft.peer(&summary.peer_device_id, summary.peer_contact_name.as_ref());
            },
            || {
                let timeout = wait_arg(timeout_seconds)?;
                let device_id = device_id_arg(device_id)?;
                if device_id == self.device.keys.public().device_id() {
                    return Err(SharelyError::Operation("cannot send to this device".into()));
                }
                let server = self.server()?;
                self.own_user_id()?;
                let share_id: [u8; 16] = crypto::random_key()[..16]
                    .try_into()
                    .expect("16 of 32 bytes");
                let (record, prepared) = {
                    let engine = self.engine.lock().map_err(operation_error)?;
                    let record = engine
                        .known_device(&device_id)
                        .map_err(operation_error)?
                        .ok_or_else(|| {
                            SharelyError::Operation(
                                "not one of this account's devices or a contact's device".into(),
                            )
                        })?;
                    let prepared = engine
                        .create_file_header(
                            Path::new(&source_path),
                            chunk_size,
                            share_id,
                            &self.device,
                        )
                        .map_err(operation_error)?;
                    (record, prepared)
                };
                let trust =
                    TrustPolicy::Known(vec![public_keys(&record).map_err(operation_error)?]);
                self.send_signal(
                    device_id.to_vec(),
                    RECEIVE_SIGNAL_KIND.into(),
                    share_id.to_vec(),
                )?;
                let mode = self.internet_mode.lock().map_err(operation_error)?.clone();
                let deadline = Instant::now() + timeout;
                let sent = runtime()?.block_on(async {
                    let endpoint = bind(&self.device, &mode).await?;
                    if mode == InternetMode::Relayed {
                        unless_cancelled(watch, async {
                            endpoint.wait_online(RELAY_WAIT).await;
                            Ok(())
                        })
                        .await?;
                    }
                    let connecting = async {
                        loop {
                            let presence =
                                server.get_presence(&self.device.keys, &device_id).map_err(
                                    |error| anyhow::anyhow!(network_error(error).to_string()),
                                )?;
                            if let Some(presence) = presence {
                                let direct: Vec<SocketAddr> = presence
                                    .endpoints
                                    .iter()
                                    .filter_map(|address| address.parse().ok())
                                    .collect();
                                let left = deadline.saturating_duration_since(Instant::now());
                                let attempt = tokio::time::timeout(
                                    left.min(CONNECT_ATTEMPT),
                                    endpoint.connect_to(
                                        &record.signing_public,
                                        presence.relay_url.as_deref(),
                                        &direct,
                                    ),
                                )
                                .await;
                                if let Ok(Ok(connection)) = attempt {
                                    break Ok(connection);
                                }
                            }
                            if Instant::now() >= deadline {
                                anyhow::bail!("the device did not start receiving in time");
                            }
                            tokio::time::sleep(Duration::from_millis(500)).await;
                        }
                    };
                    let mut connection = match unless_cancelled(watch, connecting).await {
                        Ok(connection) => connection,
                        Err(error) => {
                            endpoint.close().await;
                            return Err(error);
                        }
                    };
                    // The engine stays locked for the whole transfer, as on the LAN. The
                    // future runs in `block_on` on this thread and no other task of this
                    // runtime takes the lock, so holding it across awaits cannot deadlock.
                    let sent = {
                        let engine = self
                            .engine
                            .lock()
                            .map_err(|_| anyhow::anyhow!("engine lock poisoned"))?;
                        let sending = engine.send_file_watched(
                            &mut connection,
                            Path::new(&source_path),
                            &prepared,
                            &self.device,
                            &trust,
                            watch,
                        );
                        match unless_cancelled(watch, sending).await {
                            Ok(receiver) => summary(&engine, &prepared.header, &receiver)
                                .map(|summary| (summary, receiver)),
                            Err(error) => Err(error),
                        }
                    };
                    endpoint.close().await;
                    sent
                });
                let (summary, peer) = sent.map_err(transfer_error)?;
                self.remember(peer)?;
                Ok(summary)
            },
        )
    }
}

/// Run `work`, dropping it once `watch` is cancelled.
async fn unless_cancelled<T>(
    watch: &Watch,
    work: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    let cancelled = Arc::new(tokio::sync::Notify::new());
    let wake = cancelled.clone();
    watch.on_cancel(move || wake.notify_one());
    let result = tokio::select! {
        biased;
        () = cancelled.notified() => Err(Cancelled.into()),
        result = work => result,
    };
    watch.clear_hooks();
    result
}

fn wait_arg(seconds: u32) -> Result<Duration, SharelyError> {
    if !(1..=MAX_WAIT_SECS).contains(&seconds) {
        return Err(SharelyError::Operation(format!(
            "wait 1 to {MAX_WAIT_SECS} seconds"
        )));
    }
    Ok(Duration::from_secs(u64::from(seconds)))
}

/// Iroh needs a multi-threaded runtime; each internet transfer runs on its own.
fn runtime() -> Result<tokio::runtime::Runtime, SharelyError> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(operation_error)
}

async fn bind(device: &LocalDevice, mode: &InternetMode) -> anyhow::Result<IrohTransport> {
    let secret = device.keys.transport_secret();
    match mode {
        InternetMode::Relayed => IrohTransport::bind(&secret).await,
        InternetMode::Direct { bind_address } => {
            IrohTransport::bind_addr(&secret, bind_address.parse()?).await
        }
    }
}
