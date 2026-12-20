use crate::AsyncConnection;
use anyhow::{Context, Result, bail};
use iroh::endpoint::{Builder, Connection as IrohConnectionInner, RecvStream};
use iroh::{Endpoint, EndpointAddr, SecretKey, endpoint::presets};
use proto::WireMessage;
use std::net::SocketAddr;

const SHARELY_ALPN: &[u8] = b"sharely/1";
const MAX_FRAME_SIZE: usize = 16 * 1024 * 1024;

pub struct IrohTransport {
    endpoint: Endpoint,
}

impl IrohTransport {
    /// Bind an endpoint with n0's relays and discovery. `secret` is the device's
    /// `DeviceKeys::transport_secret`, so the endpoint id is the device's signing
    /// public key.
    pub async fn bind(secret: &[u8; 32]) -> Result<Self> {
        let endpoint = Endpoint::builder(presets::N0)
            .secret_key(SecretKey::from_bytes(secret))
            .alpns(vec![SHARELY_ALPN.to_vec()])
            .bind()
            .await?;
        Ok(Self { endpoint })
    }

    /// Bind an endpoint on one local address, with no relay or discovery.
    pub async fn bind_addr(secret: &[u8; 32], address: SocketAddr) -> Result<Self> {
        let endpoint = Builder::empty()
            .secret_key(SecretKey::from_bytes(secret))
            .bind_addr(address)?
            .crypto_provider(iroh::tls::default_provider())
            .alpns(vec![SHARELY_ALPN.to_vec()])
            .bind()
            .await?;
        Ok(Self { endpoint })
    }

    pub fn endpoint_addr(&self) -> EndpointAddr {
        self.endpoint.addr()
    }

    pub fn endpoint_id(&self) -> String {
        self.endpoint.id().to_string()
    }

    pub async fn accept(&self) -> Result<IrohConnection> {
        let incoming = self
            .endpoint
            .accept()
            .await
            .context("Iroh endpoint is closed")?;
        let connection = incoming.accept()?.await?;
        Ok(IrohConnection { connection })
    }

    pub async fn connect_addr(&self, address: EndpointAddr) -> Result<IrohConnection> {
        let connection = self.endpoint.connect(address, SHARELY_ALPN).await?;
        Ok(IrohConnection { connection })
    }

    pub async fn connect(&self, peer_id: &str) -> Result<IrohConnection> {
        let endpoint_id: iroh::EndpointId = peer_id
            .parse()
            .context("peer_id must be an Iroh EndpointId")?;
        let connection = self.endpoint.connect(endpoint_id, SHARELY_ALPN).await?;
        Ok(IrohConnection { connection })
    }
}

pub struct IrohConnection {
    connection: IrohConnectionInner,
}

impl IrohConnection {
    pub async fn send(&mut self, message: &WireMessage) -> Result<()> {
        let bytes = proto::encode(message)?;
        if bytes.len() > MAX_FRAME_SIZE {
            bail!("wire frame exceeds 16 MiB");
        }
        let len = u32::try_from(bytes.len())?;
        let mut stream = self.connection.open_uni().await?;
        stream.write_all(&len.to_be_bytes()).await?;
        stream.write_all(&bytes).await?;
        stream.finish()?;
        Ok(())
    }

    pub async fn receive(&mut self) -> Result<Option<WireMessage>> {
        let mut stream = self.connection.accept_uni().await?;
        read_message(&mut stream).await
    }
}

impl AsyncConnection for IrohConnection {
    async fn send(&mut self, message: &WireMessage) -> Result<()> {
        IrohConnection::send(self, message).await
    }

    async fn receive(&mut self) -> Result<Option<WireMessage>> {
        IrohConnection::receive(self).await
    }

    fn peer_signing_key(&self) -> Option<[u8; 32]> {
        Some(*self.connection.remote_id().as_bytes())
    }
}

async fn read_message(stream: &mut RecvStream) -> Result<Option<WireMessage>> {
    let mut len_bytes = [0u8; 4];
    let Some(read) = stream.read(&mut len_bytes).await? else {
        return Ok(None);
    };
    if read == 0 {
        return Ok(None);
    }
    if read < len_bytes.len() {
        stream.read_exact(&mut len_bytes[read..]).await?;
    }

    let len = u32::from_be_bytes(len_bytes) as usize;
    if len > MAX_FRAME_SIZE {
        bail!("wire frame exceeds 16 MiB");
    }

    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    let mut trailing = [0u8; 1];
    if matches!(stream.read(&mut trailing).await?, Some(read) if read > 0) {
        bail!("Iroh stream contains more than one wire frame");
    }
    Ok(Some(proto::decode(&bytes)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    #[tokio::test]
    async fn iroh_transport_round_trips_wire_message_over_loopback() {
        let receiver = IrohTransport::bind_addr(
            &[1; 32],
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        )
        .await
        .unwrap();
        let sender = IrohTransport::bind_addr(
            &[2; 32],
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        )
        .await
        .unwrap();
        let receiver_addr = receiver.endpoint_addr();
        let receiving = tokio::spawn(async move {
            let mut connection = receiver.accept().await.unwrap();
            (
                connection.receive().await.unwrap().unwrap(),
                connection.receive().await.unwrap().unwrap(),
            )
        });

        let mut connection = sender.connect_addr(receiver_addr).await.unwrap();
        let first = WireMessage::Hello {
            version: 1,
            device_id: [3; 16],
            capabilities: 7,
        };
        let second = WireMessage::Cancel {
            share_id: [9; 16],
            reason: "test complete".to_string(),
        };
        connection.send(&first).await.unwrap();
        connection.send(&second).await.unwrap();

        assert_eq!(receiving.await.unwrap(), (first, second));
    }
}
