use crate::AsyncConnection;
use anyhow::{Context, Result, bail};
use iroh::endpoint::{Builder, Connection as IrohConnectionInner, RecvStream};
use iroh::{Endpoint, EndpointAddr, SecretKey, endpoint::presets};
use proto::WireMessage;
use std::net::SocketAddr;
use std::time::Duration;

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

    /// Wait until the endpoint has a home relay, at most `timeout`. Returns
    /// whether it got one; an endpoint bound without relays never does.
    pub async fn wait_online(&self, timeout: Duration) -> bool {
        tokio::time::timeout(timeout, self.endpoint.online())
            .await
            .is_ok()
    }

    /// Where peers can reach this endpoint now: its home relay, if any, and its
    /// direct addresses. Publish them (for example as presence) for
    /// [`IrohTransport::connect_to`].
    pub fn reachable_at(&self) -> (Option<String>, Vec<SocketAddr>) {
        let addr = self.endpoint.addr();
        (
            addr.relay_urls().next().map(|url| url.to_string()),
            addr.ip_addrs().copied().collect(),
        )
    }

    /// Connect to the endpoint whose key is `peer_key`, through `relay_url` or
    /// any of `direct` (hints, as [`IrohTransport::reachable_at`] gives them). The
    /// connection is authenticated: it fails unless the peer holds that key.
    pub async fn connect_to(
        &self,
        peer_key: &[u8; 32],
        relay_url: Option<&str>,
        direct: &[SocketAddr],
    ) -> Result<IrohConnection> {
        let id = iroh::PublicKey::from_bytes(peer_key).context("not an endpoint key")?;
        let mut address = EndpointAddr::new(id);
        if let Some(url) = relay_url {
            address = address.with_relay_url(url.parse().context("not a relay URL")?);
        }
        for addr in direct {
            address = address.with_ip_addr(*addr);
        }
        self.connect_addr(address).await
    }

    /// Close the endpoint, letting open connections finish their last frames.
    pub async fn close(self) {
        self.endpoint.close().await;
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

    /// Wait, at most `timeout`, for the peer to close the connection. The side
    /// that sent the last message calls this before closing its endpoint, which
    /// would otherwise drop that message before the peer has read it.
    pub async fn wait_closed(&self, timeout: Duration) {
        let _ = tokio::time::timeout(timeout, self.connection.closed()).await;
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

    #[tokio::test]
    async fn a_peer_is_reached_by_its_key_and_published_addresses() {
        let local = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let receiver_secret = [4; 32];
        let receiver = IrohTransport::bind_addr(&receiver_secret, local)
            .await
            .unwrap();
        let sender = IrohTransport::bind_addr(&[5; 32], local).await.unwrap();
        let (relay, direct) = receiver.reachable_at();
        assert_eq!(relay, None, "bound without relays");
        assert!(!direct.is_empty());
        assert!(!receiver.wait_online(Duration::from_millis(50)).await);
        let receiver_key = *SecretKey::from_bytes(&receiver_secret).public().as_bytes();

        let accepting = tokio::spawn(async move {
            let mut connection = receiver.accept().await.unwrap();
            connection.receive().await.unwrap().unwrap()
        });
        let mut connection = sender
            .connect_to(&receiver_key, None, &direct)
            .await
            .unwrap();
        assert_eq!(connection.peer_signing_key(), Some(receiver_key));
        let hello = WireMessage::Hello {
            version: 1,
            device_id: [6; 16],
            capabilities: 0,
        };
        connection.send(&hello).await.unwrap();
        assert_eq!(accepting.await.unwrap(), hello);

        // The same addresses under another key do not connect.
        let wrong = *SecretKey::from_bytes(&[7; 32]).public().as_bytes();
        let attempt = tokio::time::timeout(
            Duration::from_secs(2),
            sender.connect_to(&wrong, None, &direct),
        )
        .await;
        assert!(!matches!(attempt, Ok(Ok(_))));
        sender.close().await;
    }
}
