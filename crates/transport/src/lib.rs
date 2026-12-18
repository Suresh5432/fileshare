use anyhow::Result;
use proto::WireMessage;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};

pub trait Transport: Send + Sync {
    fn connect(&self, peer_id: &str) -> Result<Box<dyn Connection>>;
}

pub trait Connection: Send {
    fn send(&mut self, message: &WireMessage) -> Result<()>;
    fn receive(&mut self) -> Result<Option<WireMessage>>;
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
}
