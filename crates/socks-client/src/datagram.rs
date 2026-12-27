use std::net::SocketAddr;

use socks_proto::{Command, IntoTargetAddr, TargetAddr, UdpHeader};
use tokio::net::{TcpStream, ToSocketAddrs, UdpSocket};
use tokio::time::timeout;

use crate::config::ClientConfig;
use crate::error::{ClientError, Result};
use crate::handshake::{authenticate, send_command};

/// A UDP socket associated with a SOCKS5 proxy (UDP ASSOCIATE, 0x03).
///
/// Keeps the underlying TCP control connection alive until dropped.
#[derive(Debug)]
pub struct Socks5Datagram {
    socket: UdpSocket,
    _control: TcpStream,
    proxy_udp_addr: SocketAddr,
}

impl Socks5Datagram {
    /// Establish a UDP Associate session with the SOCKS5 `proxy`.
    pub async fn bind<P>(proxy: P) -> Result<Self>
    where
        P: ToSocketAddrs,
    {
        Self::bind_with_config(proxy, &ClientConfig::default()).await
    }

    pub async fn bind_with_config<P>(proxy: P, config: &ClientConfig) -> Result<Self>
    where
        P: ToSocketAddrs,
    {
        let fut = async {
            let mut control = TcpStream::connect(proxy).await?;
            let proxy_peer = control.peer_addr()?;

            let local_bind = if proxy_peer.is_ipv6() {
                "[::]:0"
            } else {
                "0.0.0.0:0"
            };
            let socket = UdpSocket::bind(local_bind).await?;

            authenticate(&mut control, &config.auth).await?;
            let relay_target =
                send_command(&mut control, Command::UdpAssociate, TargetAddr::unspecified_v4())
                    .await?;

            let mut proxy_udp_addr = relay_target.resolve().await?;
            // If the server returned 0.0.0.0 / :: as BND.ADDR, substitute the proxy's TCP IP.
            if proxy_udp_addr.ip().is_unspecified() {
                proxy_udp_addr.set_ip(proxy_peer.ip());
            }

            Ok(Self {
                socket,
                _control: control,
                proxy_udp_addr,
            })
        };

        match config.timeout {
            Some(dur) => timeout(dur, fut).await.map_err(|_| ClientError::Timeout)?,
            None => fut.await,
        }
    }

    pub fn proxy_udp_addr(&self) -> SocketAddr {
        self.proxy_udp_addr
    }

    pub fn local_addr(&self) -> Result<SocketAddr> {
        Ok(self.socket.local_addr()?)
    }

    /// Send a UDP payload to `target` through the SOCKS5 UDP relay.
    pub async fn send_to<T>(&self, data: &[u8], target: T) -> Result<usize>
    where
        T: IntoTargetAddr,
    {
        let header = UdpHeader::new(target.into_target_addr());
        let packet = header.encode_datagram(data)?;
        self.socket.send_to(&packet, self.proxy_udp_addr).await?;
        Ok(data.len())
    }

    /// Receive a UDP payload from the SOCKS5 UDP relay, returning `(bytes_written, source_addr)`.
    pub async fn recv_from(&self, buf: &mut [u8]) -> Result<(usize, TargetAddr)> {
        let mut raw = vec![0u8; 65535];
        let (n, _) = self.socket.recv_from(&mut raw).await?;
        let (header, payload) = UdpHeader::decode_datagram(&raw[..n])?;
        let copy_len = payload.len().min(buf.len());
        buf[..copy_len].copy_from_slice(&payload[..copy_len]);
        Ok((copy_len, header.target))
    }
}
