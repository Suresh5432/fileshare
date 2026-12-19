use anyhow::Result;
use proto::WireMessage;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex};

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
        Ok(TcpConnection { stream })
    }

    pub fn local_addr(&self) -> Result<std::net::SocketAddr> {
        Ok(self.listener.local_addr()?)
    }
}

pub struct TcpConnection {
    stream: TcpStream,
}

impl TcpConnection {
    pub fn connect(address: impl ToSocketAddrs) -> Result<Self> {
        let stream = TcpStream::connect(address)?;
        stream.set_nodelay(true)?;
        Ok(Self { stream })
    }

    pub fn set_timeout(&self, timeout: std::time::Duration) -> Result<()> {
        self.stream.set_read_timeout(Some(timeout))?;
        self.stream.set_write_timeout(Some(timeout))?;
        Ok(())
    }

    pub fn peer_addr(&self) -> Result<SocketAddr> {
        Ok(self.stream.peer_addr()?)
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
        match self.stream.read_exact(&mut len_bytes) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        let len = u32::from_be_bytes(len_bytes) as usize;
        if len > 16 * 1024 * 1024 {
            anyhow::bail!("wire frame exceeds 16 MiB");
        }
        let mut bytes = vec![0u8; len];
        self.stream.read_exact(&mut bytes)?;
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
    pub device_id: [u8; 16],
    pub address: SocketAddr,
}

#[derive(Debug)]
pub struct LanAdvertiser {
    running: Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<Result<()>>>,
}

impl LanAdvertiser {
    pub fn start(device_id: [u8; 16], tcp_port: u16) -> Result<Self> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, LAN_DISCOVERY_PORT))?;
        socket.set_read_timeout(Some(std::time::Duration::from_millis(100)))?;
        let running = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let advertiser_running = running.clone();
        let handle = std::thread::spawn(move || {
            let mut probe = [0u8; 17];
            let mut response = [0u8; 19];
            response[0] = 2;
            response[1..17].copy_from_slice(&device_id);
            response[17..19].copy_from_slice(&tcp_port.to_be_bytes());
            while advertiser_running.load(std::sync::atomic::Ordering::Acquire) {
                match socket.recv_from(&mut probe) {
                    Ok((17, source)) if probe[0] == 1 => {
                        let _ = socket.send_to(&response, source);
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
    discover_lan_peers_at(
        timeout,
        SocketAddr::new(Ipv4Addr::BROADCAST.into(), LAN_DISCOVERY_PORT),
    )
}

fn discover_lan_peers_at(
    timeout: std::time::Duration,
    destination: SocketAddr,
) -> Result<Vec<LanPeer>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    if matches!(destination.ip(), std::net::IpAddr::V4(address) if address.is_broadcast()) {
        socket.set_broadcast(true)?;
    }
    socket.set_read_timeout(Some(std::time::Duration::from_millis(50)))?;

    let mut probe = [0u8; 17];
    probe[0] = 1;
    probe[1..17].fill(0);
    socket.send_to(&probe, destination)?;

    let deadline = std::time::Instant::now() + timeout;
    let mut peers = std::collections::HashMap::<[u8; 16], LanPeer>::new();
    let mut response = [0u8; 19];
    while std::time::Instant::now() < deadline {
        match socket.recv_from(&mut response) {
            Ok((19, source)) if response[0] == 2 => {
                let mut device_id = [0u8; 16];
                device_id.copy_from_slice(&response[1..17]);
                let tcp_port = u16::from_be_bytes([response[17], response[18]]);
                peers.insert(
                    device_id,
                    LanPeer {
                        device_id,
                        address: SocketAddr::new(source.ip(), tcp_port),
                    },
                );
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
        )
        .unwrap();
        drop(advertiser);

        assert!(
            peers
                .iter()
                .any(|peer| { peer.device_id == device_id && peer.address.port() == 7878 })
        );
    }

    #[test]
    fn tcp_connection_exposes_peer_address_and_timeout() {
        let server = TcpTransport::listen("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let sender = std::thread::spawn(move || TcpConnection::connect(address).unwrap());

        let receiver = server.accept().unwrap();
        let sender = sender.join().unwrap();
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
