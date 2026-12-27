use anyhow::Result;
use proto::WireMessage;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(feature = "iroh-transport")]
mod iroh_transport;
#[cfg(feature = "iroh-transport")]
pub use iroh_transport::IrohTransport;

pub trait Transport: Send + Sync {
    fn connect(&self, peer_id: &str) -> Result<Box<dyn Connection>>;
}

pub trait Connection: Send {
    fn send(&mut self, message: &WireMessage) -> Result<()>;
    fn receive(&mut self) -> Result<Option<WireMessage>>;
}

#[allow(async_fn_in_trait)]
pub trait AsyncConnection: Send {
    async fn send(&mut self, message: &WireMessage) -> Result<()>;
    async fn receive(&mut self) -> Result<Option<WireMessage>>;

    /// The Ed25519 key the transport proved the peer holds, if it authenticates
    /// peers itself (Iroh does: its endpoint key is the device's signing key). A
    /// transfer then refuses a peer that identifies as another device.
    fn peer_signing_key(&self) -> Option<[u8; 32]> {
        None
    }
}

const NOISE_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const NOISE_PROLOGUE: &[u8] = b"sharely-radio/1";

#[derive(Clone)]
pub struct NoiseIdentity {
    private: Vec<u8>,
    public: Vec<u8>,
}

impl NoiseIdentity {
    pub fn generate() -> Result<Self> {
        let builder = snow::Builder::new(NOISE_PATTERN.parse()?);
        let keypair = builder.generate_keypair()?;
        Ok(Self {
            private: keypair.private,
            public: keypair.public,
        })
    }

    pub fn public_key(&self) -> &[u8] {
        &self.public
    }
}

pub struct NoiseServer {
    listener: TcpListener,
}

impl NoiseServer {
    pub fn listen(address: impl ToSocketAddrs) -> Result<Self> {
        Ok(Self {
            listener: TcpListener::bind(address)?,
        })
    }

    pub fn accept(&self, identity: &NoiseIdentity) -> Result<NoiseConnection> {
        let (stream, _) = self.listener.accept()?;
        stream.set_nodelay(true)?;
        NoiseConnection::handshake_responder(stream, identity)
    }

    pub fn local_addr(&self) -> Result<SocketAddr> {
        Ok(self.listener.local_addr()?)
    }
}

pub struct NoiseConnection {
    stream: TcpStream,
    transport: snow::TransportState,
    remote_static: Vec<u8>,
}

impl NoiseConnection {
    pub fn connect(address: impl ToSocketAddrs, identity: &NoiseIdentity) -> Result<Self> {
        let stream = TcpStream::connect(address)?;
        stream.set_nodelay(true)?;
        Self::handshake_initiator(stream, identity)
    }

    pub fn remote_static(&self) -> &[u8] {
        &self.remote_static
    }

    pub fn verify_remote(&self, expected_public_key: &[u8]) -> bool {
        self.remote_static.len() == expected_public_key.len()
            && self
                .remote_static
                .iter()
                .zip(expected_public_key)
                .all(|(a, b)| a == b)
    }

    fn handshake_initiator(mut stream: TcpStream, identity: &NoiseIdentity) -> Result<Self> {
        let mut handshake = snow::Builder::new(NOISE_PATTERN.parse()?)
            .prologue(NOISE_PROLOGUE)?
            .local_private_key(&identity.private)?
            .build_initiator()?;
        let mut buffer = vec![0u8; 65535];

        let len = handshake.write_message(&[], &mut buffer)?;
        write_noise_frame(&mut stream, &buffer[..len])?;
        let msg2 = read_noise_frame(&mut stream)?;
        handshake.read_message(&msg2, &mut buffer)?;
        let len = handshake.write_message(&[], &mut buffer)?;
        write_noise_frame(&mut stream, &buffer[..len])?;

        let remote_static = handshake
            .get_remote_static()
            .ok_or_else(|| {
                anyhow::anyhow!("Noise handshake did not authenticate remote static key")
            })?
            .to_vec();
        let transport = handshake.into_transport_mode()?;
        Ok(Self {
            stream,
            transport,
            remote_static,
        })
    }

    fn handshake_responder(mut stream: TcpStream, identity: &NoiseIdentity) -> Result<Self> {
        let mut handshake = snow::Builder::new(NOISE_PATTERN.parse()?)
            .prologue(NOISE_PROLOGUE)?
            .local_private_key(&identity.private)?
            .build_responder()?;
        let mut buffer = vec![0u8; 65535];

        let msg1 = read_noise_frame(&mut stream)?;
        handshake.read_message(&msg1, &mut buffer)?;
        let len = handshake.write_message(&[], &mut buffer)?;
        write_noise_frame(&mut stream, &buffer[..len])?;
        let msg3 = read_noise_frame(&mut stream)?;
        handshake.read_message(&msg3, &mut buffer)?;

        let remote_static = handshake
            .get_remote_static()
            .ok_or_else(|| {
                anyhow::anyhow!("Noise handshake did not authenticate remote static key")
            })?
            .to_vec();
        let transport = handshake.into_transport_mode()?;
        Ok(Self {
            stream,
            transport,
            remote_static,
        })
    }

    pub fn set_timeout(&self, timeout: std::time::Duration) -> Result<()> {
        self.stream.set_read_timeout(Some(timeout))?;
        self.stream.set_write_timeout(Some(timeout))?;
        Ok(())
    }
}

impl Connection for NoiseConnection {
    fn send(&mut self, message: &WireMessage) -> Result<()> {
        let plaintext = proto::encode(message)?;
        let mut ciphertext = vec![0u8; plaintext.len() + 16];
        let len = self.transport.write_message(&plaintext, &mut ciphertext)?;
        write_noise_frame(&mut self.stream, &ciphertext[..len])
    }

    fn receive(&mut self) -> Result<Option<WireMessage>> {
        let ciphertext = match read_noise_frame(&mut self.stream) {
            Ok(bytes) => bytes,
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::UnexpectedEof) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let mut plaintext = vec![0u8; ciphertext.len()];
        let len = self.transport.read_message(&ciphertext, &mut plaintext)?;
        plaintext.truncate(len);
        Ok(Some(proto::decode(&plaintext)?))
    }
}

fn write_noise_frame(stream: &mut TcpStream, bytes: &[u8]) -> Result<()> {
    if bytes.len() > 16 * 1024 * 1024 {
        anyhow::bail!("Noise frame exceeds 16 MiB");
    }
    stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
    stream.write_all(bytes)?;
    stream.flush()?;
    Ok(())
}

fn read_noise_frame(stream: &mut TcpStream) -> Result<Vec<u8>> {
    let mut len_bytes = [0u8; 4];
    match stream.read_exact(&mut len_bytes) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Err(error.into()),
        Err(error) => return Err(error.into()),
    }
    let len = u32::from_be_bytes(len_bytes) as usize;
    if len > 16 * 1024 * 1024 {
        anyhow::bail!("Noise frame exceeds 16 MiB");
    }
    let mut bytes = vec![0u8; len];
    stream.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[derive(Clone, Default)]
pub struct MemoryTransport {
    queues: Arc<Mutex<VecDeque<WireMessage>>>,
}

impl Transport for MemoryTransport {
    fn connect(&self, _peer_id: &str) -> Result<Box<dyn Connection>> {
        Ok(Box::new(MemoryConnection {
            queues: self.queues.clone(),
        }))
    }
}

struct MemoryConnection {
    queues: Arc<Mutex<VecDeque<WireMessage>>>,
}

impl Connection for MemoryConnection {
    fn send(&mut self, message: &WireMessage) -> Result<()> {
        self.queues.lock().unwrap().push_back(message.clone());
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<WireMessage>> {
        Ok(self.queues.lock().unwrap().pop_front())
    }
}

#[derive(Debug)]
pub struct TcpTransport;

impl TcpTransport {
    pub fn listen(address: impl ToSocketAddrs) -> Result<TcpServer> {
        Ok(TcpServer {
            listener: TcpListener::bind(address)?,
        })
    }
}

pub struct TcpServer {
    listener: TcpListener,
}

impl TcpServer {
    pub fn accept(&self) -> Result<TcpConnection> {
        let (stream, _) = self.listener.accept()?;
        stream.set_nodelay(true)?;
        Ok(TcpConnection::from_stream(stream))
    }

    /// Wait for a connection, giving up with `None` once `stop` returns true.
    /// `stop` is checked about every 100 ms.
    pub fn accept_until(&self, stop: impl Fn() -> bool) -> Result<Option<TcpConnection>> {
        self.listener.set_nonblocking(true)?;
        let accepted = loop {
            match self.listener.accept() {
                Ok((stream, _)) => break Ok(Some(stream)),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if stop() {
                        break Ok(None);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(error) => break Err(error),
            }
        };
        self.listener.set_nonblocking(false)?;
        let Some(stream) = accepted? else {
            return Ok(None);
        };
        // Some platforms hand a non-blocking listener's sockets out non-blocking.
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        Ok(Some(TcpConnection::from_stream(stream)))
    }

    pub fn local_addr(&self) -> Result<std::net::SocketAddr> {
        Ok(self.listener.local_addr()?)
    }
}

pub struct TcpConnection {
    stream: TcpStream,
    /// The read timeout the caller set, if any.
    read_timeout: Option<Duration>,
    /// Set by a closer. While a closer exists, reads wake every
    /// [`CLOSE_POLL`] to check it: on Windows, shutting a socket down from
    /// another thread does not wake a blocked read.
    closed: Option<Arc<AtomicBool>>,
}

/// How often a read checks whether its connection was closed.
const CLOSE_POLL: Duration = Duration::from_millis(100);

impl TcpConnection {
    fn from_stream(stream: TcpStream) -> Self {
        Self {
            stream,
            read_timeout: None,
            closed: None,
        }
    }

    pub fn connect(address: impl ToSocketAddrs) -> Result<Self> {
        let stream = TcpStream::connect(address)?;
        stream.set_nodelay(true)?;
        Ok(Self::from_stream(stream))
    }

    pub fn set_timeout(&mut self, timeout: Duration) -> Result<()> {
        self.read_timeout = Some(timeout);
        self.stream
            .set_read_timeout(Some(self.socket_read_timeout()))?;
        self.stream.set_write_timeout(Some(timeout))?;
        Ok(())
    }

    /// The timeout to give the socket: the caller's, made short enough to
    /// notice a close while a closer exists.
    fn socket_read_timeout(&self) -> Duration {
        match (self.read_timeout, &self.closed) {
            (Some(timeout), Some(_)) => timeout.min(CLOSE_POLL),
            (Some(timeout), None) => timeout,
            (None, _) => CLOSE_POLL,
        }
    }

    /// Fill `buf`, keeping what has arrived across the socket's short timeouts.
    /// Returns `Ok(false)` if the peer closed before the first byte.
    fn read_full(&mut self, buf: &mut [u8]) -> std::io::Result<bool> {
        use std::io::ErrorKind;
        let mut filled = 0;
        let mut idle_since = Instant::now();
        while filled < buf.len() {
            match self.stream.read(&mut buf[filled..]) {
                Ok(0) if filled == 0 => return Ok(false),
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(read) => {
                    filled += read;
                    idle_since = Instant::now();
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    let Some(closed) = &self.closed else {
                        return Err(error);
                    };
                    if closed.load(Ordering::SeqCst) {
                        return Err(std::io::Error::new(
                            ErrorKind::ConnectionAborted,
                            "the connection was closed",
                        ));
                    }
                    if self
                        .read_timeout
                        .is_some_and(|timeout| idle_since.elapsed() >= timeout)
                    {
                        return Err(error);
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Ok(true)
    }

    pub fn peer_addr(&self) -> Result<SocketAddr> {
        Ok(self.stream.peer_addr()?)
    }

    /// Something that closes this connection from another thread, so a read or
    /// write blocked on it returns at once with an error.
    pub fn closer(&mut self) -> Result<impl FnOnce() + Send + 'static> {
        let stream = self.stream.try_clone()?;
        let closed = self.closed.get_or_insert_with(Default::default).clone();
        self.stream
            .set_read_timeout(Some(self.socket_read_timeout()))?;
        Ok(move || {
            closed.store(true, Ordering::SeqCst);
            // Wakes a blocked read or write at once where the platform allows;
            // elsewhere the read notices the flag within CLOSE_POLL.
            let _ = stream.shutdown(std::net::Shutdown::Both);
        })
    }
}

impl Connection for TcpConnection {
    fn send(&mut self, message: &WireMessage) -> Result<()> {
        let bytes = proto::encode(message)?;
        let len = u32::try_from(bytes.len())?;
        self.stream.write_all(&len.to_be_bytes())?;
        self.stream.write_all(&bytes)?;
        self.stream.flush()?;
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<WireMessage>> {
        let mut len_bytes = [0u8; 4];
        if !self.read_full(&mut len_bytes)? {
            return Ok(None);
        }
        let len = u32::from_be_bytes(len_bytes) as usize;
        if len > 16 * 1024 * 1024 {
            anyhow::bail!("wire frame exceeds 16 MiB");
        }
        let mut bytes = vec![0u8; len];
        if !self.read_full(&mut bytes)? {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
        }
        Ok(Some(proto::decode(&bytes)?))
    }
}

impl Transport for TcpTransport {
    fn connect(&self, peer_id: &str) -> Result<Box<dyn Connection>> {
        Ok(Box::new(TcpConnection::connect(peer_id)?))
    }
}

pub const LAN_DISCOVERY_PORT: u16 = 46821;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanPeer {
    /// A random id the receiver picked for this session; it names no device.
    pub device_id: [u8; 16],
    pub address: SocketAddr,
    /// The receiver's signature over `lan_presence_message` for the probe's
    /// challenge, if it sent one. Only a device that already has the receiver's
    /// public key can check it, so it tells nobody else who the receiver is.
    pub presence: Option<[u8; 64]>,
    /// What the receiver calls itself, if it tells. Nothing proves it.
    pub name: Option<String>,
}

/// Signs a presence message with the receiving device's key.
pub type PresenceSigner = Box<dyn Fn(&[u8]) -> [u8; 64] + Send>;

/// What a receiver signs in answer to a probe: the prober's fresh challenge, so a
/// recorded answer cannot be replayed, and the id and port it advertises.
pub fn lan_presence_message(challenge: &[u8; 16], device_id: &[u8; 16], tcp_port: u16) -> Vec<u8> {
    let mut message = Vec::with_capacity(22 + 16 + 16 + 2);
    message.extend_from_slice(b"sharely-lan-presence/1");
    message.extend_from_slice(challenge);
    message.extend_from_slice(device_id);
    message.extend_from_slice(&tcp_port.to_be_bytes());
    message
}

const PROBE: u8 = 1;
const ANSWER: u8 = 2;
const PRESENCE: u8 = 3;
const ANSWER_LEN: usize = 19;
const PRESENCE_LEN: usize = 1 + 16 + 2 + 64;
const NAME: u8 = 4;
/// A name is cut to this many bytes.
const NAME_BYTES: usize = 60;

#[derive(Debug)]
pub struct LanAdvertiser {
    running: Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<Result<()>>>,
}

impl LanAdvertiser {
    pub fn start(device_id: [u8; 16], tcp_port: u16) -> Result<Self> {
        Self::spawn(device_id, tcp_port, None, None)
    }

    /// Advertise as `start` does, and also answer each probe that carries a
    /// challenge with a presence signature made by `sign`.
    pub fn start_with_presence(
        device_id: [u8; 16],
        tcp_port: u16,
        sign: PresenceSigner,
    ) -> Result<Self> {
        Self::spawn(device_id, tcp_port, Some(sign), None)
    }

    /// As `start_with_presence`, and tell everyone who looks `name`. Only for a receiver
    /// that takes files from anyone: the others are known by their signature.
    pub fn start_with_name(
        device_id: [u8; 16],
        tcp_port: u16,
        sign: PresenceSigner,
        name: &str,
    ) -> Result<Self> {
        let mut end = name.len().min(NAME_BYTES);
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        Self::spawn(
            device_id,
            tcp_port,
            Some(sign),
            Some(name[..end].to_owned()),
        )
    }

    fn spawn(
        device_id: [u8; 16],
        tcp_port: u16,
        sign: Option<PresenceSigner>,
        name: Option<String>,
    ) -> Result<Self> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, LAN_DISCOVERY_PORT))?;
        socket.set_read_timeout(Some(std::time::Duration::from_millis(100)))?;
        let running = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let advertiser_running = running.clone();
        let handle = std::thread::spawn(move || {
            let mut probe = [0u8; 17];
            let mut answer = [0u8; ANSWER_LEN];
            answer[0] = ANSWER;
            answer[1..17].copy_from_slice(&device_id);
            answer[17..19].copy_from_slice(&tcp_port.to_be_bytes());
            while advertiser_running.load(std::sync::atomic::Ordering::Acquire) {
                match socket.recv_from(&mut probe) {
                    Ok((17, source)) if probe[0] == PROBE => {
                        // The plain answer first, which older senders understand.
                        let _ = socket.send_to(&answer, source);
                        if let Some(name) = &name {
                            let mut named = vec![NAME];
                            named.extend_from_slice(&answer[1..19]);
                            named.extend_from_slice(name.as_bytes());
                            let _ = socket.send_to(&named, source);
                        }
                        let mut challenge = [0u8; 16];
                        challenge.copy_from_slice(&probe[1..17]);
                        if let Some(sign) = &sign
                            && challenge != [0u8; 16]
                        {
                            let signature =
                                sign(&lan_presence_message(&challenge, &device_id, tcp_port));
                            let mut presence = [0u8; PRESENCE_LEN];
                            presence[0] = PRESENCE;
                            presence[1..19].copy_from_slice(&answer[1..19]);
                            presence[19..].copy_from_slice(&signature);
                            let _ = socket.send_to(&presence, source);
                        }
                    }
                    Ok(_) => {}
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            || error.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(error) => return Err(error.into()),
                }
            }
            Ok(())
        });
        Ok(Self {
            running,
            handle: Some(handle),
        })
    }
}

impl Drop for LanAdvertiser {
    fn drop(&mut self) {
        self.running
            .store(false, std::sync::atomic::Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub fn discover_lan_peers(timeout: std::time::Duration) -> Result<Vec<LanPeer>> {
    discover_lan_peers_with_challenge(timeout, [0; 16])
}

/// Discover receivers, asking each to sign `challenge` (pick it at random for
/// every search) so the caller can recognise the devices it knows.
pub fn discover_lan_peers_with_challenge(
    timeout: std::time::Duration,
    challenge: [u8; 16],
) -> Result<Vec<LanPeer>> {
    discover_lan_peers_at(
        timeout,
        SocketAddr::new(Ipv4Addr::BROADCAST.into(), LAN_DISCOVERY_PORT),
        challenge,
    )
}

fn discover_lan_peers_at(
    timeout: std::time::Duration,
    destination: SocketAddr,
    challenge: [u8; 16],
) -> Result<Vec<LanPeer>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    if matches!(destination.ip(), std::net::IpAddr::V4(address) if address.is_broadcast()) {
        socket.set_broadcast(true)?;
    }
    socket.set_read_timeout(Some(std::time::Duration::from_millis(50)))?;

    let mut probe = [0u8; 17];
    probe[0] = PROBE;
    probe[1..17].copy_from_slice(&challenge);
    socket.send_to(&probe, destination)?;

    let deadline = std::time::Instant::now() + timeout;
    let mut peers = std::collections::HashMap::<[u8; 16], LanPeer>::new();
    let mut packet = [0u8; 128];
    while std::time::Instant::now() < deadline {
        match socket.recv_from(&mut packet) {
            Ok((length, source))
                if (length == ANSWER_LEN && packet[0] == ANSWER)
                    || (length == PRESENCE_LEN && packet[0] == PRESENCE)
                    || (length > ANSWER_LEN && packet[0] == NAME) =>
            {
                let mut device_id = [0u8; 16];
                device_id.copy_from_slice(&packet[1..17]);
                let tcp_port = u16::from_be_bytes([packet[17], packet[18]]);
                let peer = peers.entry(device_id).or_insert(LanPeer {
                    device_id,
                    address: SocketAddr::new(source.ip(), tcp_port),
                    presence: None,
                    name: None,
                });
                if packet[0] == NAME {
                    peer.name = std::str::from_utf8(&packet[ANSWER_LEN..length])
                        .ok()
                        .map(str::to_owned);
                }
                if packet[0] == PRESENCE {
                    let mut signature = [0u8; 64];
                    signature.copy_from_slice(&packet[19..PRESENCE_LEN]);
                    peer.address = SocketAddr::new(source.ip(), tcp_port);
                    peer.presence = Some(signature);
                }
            }
            Ok(_) => {}
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(peers.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_until_gives_up_and_still_accepts_later() {
        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let started = std::time::Instant::now();
        assert!(server.accept_until(|| true).unwrap().is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(2));

        let address = server.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut connection = TcpConnection::connect(address).unwrap();
            connection
                .send(&WireMessage::Hello {
                    version: 1,
                    device_id: [3u8; 16],
                    capabilities: 7,
                })
                .unwrap();
        });
        let mut connection = server.accept_until(|| false).unwrap().unwrap();
        assert!(matches!(
            connection.receive().unwrap(),
            Some(WireMessage::Hello { version: 1, .. })
        ));
        client.join().unwrap();
    }

    #[test]
    fn a_closer_wakes_a_blocked_read() {
        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        // The client connects and then sends nothing.
        let client = TcpConnection::connect(address).unwrap();
        let mut connection = server.accept().unwrap();
        let close = connection.closer().unwrap();
        // The close is noticed even if the platform does not wake the read.
        let closing = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            close();
        });
        let started = std::time::Instant::now();
        assert!(!matches!(connection.receive(), Ok(Some(_))));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        closing.join().unwrap();
        drop(client);
    }

    #[test]
    fn a_frame_split_across_close_polls_arrives_whole() {
        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let sender = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            let bytes = proto::encode(&WireMessage::Hello {
                version: 1,
                device_id: [7; 16],
                capabilities: 0,
            })
            .unwrap();
            let mut frame = (bytes.len() as u32).to_be_bytes().to_vec();
            frame.extend_from_slice(&bytes);
            // Half the frame, then the rest after several close polls.
            let (first, rest) = frame.split_at(2);
            stream.write_all(first).unwrap();
            std::thread::sleep(CLOSE_POLL * 3);
            stream.write_all(rest).unwrap();
            stream
        });
        let mut connection = server.accept().unwrap();
        let _close = connection.closer().unwrap();
        assert!(matches!(
            connection.receive(),
            Ok(Some(WireMessage::Hello { version: 1, .. }))
        ));
        drop(sender.join().unwrap());
        assert!(matches!(connection.receive(), Ok(None)));
    }

    #[test]
    fn a_read_timeout_still_applies_with_a_closer() {
        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let client = TcpConnection::connect(address).unwrap();
        let mut connection = server.accept().unwrap();
        let _close = connection.closer().unwrap();
        connection.set_timeout(CLOSE_POLL * 3).unwrap();
        let started = Instant::now();
        assert!(connection.receive().is_err());
        let waited = started.elapsed();
        assert!(
            waited >= CLOSE_POLL * 3 && waited < Duration::from_secs(5),
            "{waited:?}"
        );
        drop(client);
    }

    #[test]
    fn noise_transport_mutually_authenticates_and_round_trips() {
        let initiator_identity = NoiseIdentity::generate().unwrap();
        let responder_identity = NoiseIdentity::generate().unwrap();
        let server = NoiseServer::listen("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let responder_identity_clone = responder_identity.clone();
        let initiator_public = initiator_identity.public_key().to_vec();
        let responder_public = responder_identity.public_key().to_vec();

        let responder = std::thread::spawn(move || {
            let mut connection = server.accept(&responder_identity_clone).unwrap();
            assert!(connection.verify_remote(&initiator_public));
            let message = connection.receive().unwrap().unwrap();
            connection
                .send(&WireMessage::Receipt {
                    share_id: [9u8; 16],
                    signed: vec![1, 2, 3],
                })
                .unwrap();
            message
        });

        let mut connection = NoiseConnection::connect(address, &initiator_identity).unwrap();
        assert!(connection.verify_remote(&responder_public));
        connection
            .send(&WireMessage::Hello {
                version: 1,
                device_id: [3u8; 16],
                capabilities: 7,
            })
            .unwrap();
        let receipt = connection.receive().unwrap().unwrap();
        let received = responder.join().unwrap();

        assert_eq!(
            received,
            WireMessage::Hello {
                version: 1,
                device_id: [3u8; 16],
                capabilities: 7,
            }
        );
        assert_eq!(
            receipt,
            WireMessage::Receipt {
                share_id: [9u8; 16],
                signed: vec![1, 2, 3],
            }
        );
    }

    #[test]
    fn tcp_connection_round_trips_wire_message() {
        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let sender = std::thread::spawn(move || {
            let mut connection = TcpConnection::connect(address).unwrap();
            connection
                .send(&WireMessage::Hello {
                    version: 1,
                    device_id: [3u8; 16],
                    capabilities: 7,
                })
                .unwrap();
        });
        let mut receiver = server.accept().unwrap();
        let message = receiver.receive().unwrap().unwrap();
        sender.join().unwrap();

        assert_eq!(
            message,
            WireMessage::Hello {
                version: 1,
                device_id: [3u8; 16],
                capabilities: 7,
            }
        );
    }

    #[test]
    fn lan_advertiser_is_discoverable() {
        let device_id = [7u8; 16];
        let advertiser = LanAdvertiser::start(device_id, 7878).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));

        let peers = discover_lan_peers_at(
            std::time::Duration::from_millis(250),
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), LAN_DISCOVERY_PORT),
            [0; 16],
        )
        .unwrap();
        drop(advertiser);

        assert!(peers.iter().any(|peer| {
            peer.device_id == device_id && peer.address.port() == 7878 && peer.presence.is_none()
        }));

        // A receiver for anyone tells its name, cut where a letter ends.
        let long = format!("mia {}", "é".repeat(40));
        let advertiser =
            LanAdvertiser::start_with_name(device_id, 7880, Box::new(|_| [0; 64]), &long).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let peers = discover_lan_peers_at(
            std::time::Duration::from_millis(250),
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), LAN_DISCOVERY_PORT),
            [0; 16],
        )
        .unwrap();
        drop(advertiser);
        let name = peers[0].name.clone().unwrap();
        assert_eq!(name, format!("mia {}", "é".repeat(28)));
        assert_eq!(peers[0].address.port(), 7880);

        // With a signer, a probe's challenge is answered with a presence signature
        // over the message for that challenge; a probe without one gets none.
        let signed = Arc::new(std::sync::Mutex::new(Vec::<Vec<u8>>::new()));
        let recorder = signed.clone();
        let advertiser = LanAdvertiser::start_with_presence(
            device_id,
            7879,
            Box::new(move |message| {
                recorder.lock().unwrap().push(message.to_vec());
                [message.len() as u8; 64]
            }),
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let localhost = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), LAN_DISCOVERY_PORT);
        let challenge = [5u8; 16];
        let peers =
            discover_lan_peers_at(std::time::Duration::from_millis(250), localhost, challenge)
                .unwrap();
        let unchallenged =
            discover_lan_peers_at(std::time::Duration::from_millis(250), localhost, [0; 16])
                .unwrap();
        drop(advertiser);

        let expected = lan_presence_message(&challenge, &device_id, 7879);
        let peer = peers
            .iter()
            .find(|peer| peer.address.port() == 7879)
            .unwrap();
        assert_eq!(peer.presence, Some([expected.len() as u8; 64]));
        assert_eq!(*signed.lock().unwrap(), vec![expected]);
        assert!(unchallenged.iter().all(|peer| peer.presence.is_none()));
    }

    #[test]
    fn tcp_connection_exposes_peer_address_and_timeout() {
        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let sender = std::thread::spawn(move || TcpConnection::connect(address).unwrap());

        let mut receiver = server.accept().unwrap();
        let mut sender = sender.join().unwrap();
        assert_eq!(
            receiver.peer_addr().unwrap().ip(),
            sender.peer_addr().unwrap().ip()
        );

        sender
            .set_timeout(std::time::Duration::from_millis(100))
            .unwrap();
        receiver
            .set_timeout(std::time::Duration::from_millis(100))
            .unwrap();
    }
}
