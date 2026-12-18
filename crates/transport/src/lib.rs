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
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_broadcast(true)?;
    socket.set_read_timeout(Some(std::time::Duration::from_millis(50)))?;

    let mut probe = [0u8; 17];
    probe[0] = 1;
    probe[1..17].fill(0);
    socket.send_to(&probe, (Ipv4Addr::BROADCAST, LAN_DISCOVERY_PORT))?;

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

        let peers = discover_lan_peers(std::time::Duration::from_millis(250)).unwrap();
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
