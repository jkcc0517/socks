use socks_proto::{Command, IntoTargetAddr, ReplyCode, SocksReply, TargetAddr};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, ToSocketAddrs};
use tokio::time::timeout;

use crate::config::ClientConfig;
use crate::error::{ClientError, Result};
use crate::handshake::{authenticate, send_command};
use crate::stream::Socks5Stream;

/// A SOCKS5 TCP BIND listener (0x02) waiting for an incoming connection on the proxy.
#[derive(Debug)]
pub struct Socks5Listener<T = TcpStream> {
    stream: T,
    bound_addr: TargetAddr,
}

impl Socks5Listener<TcpStream> {
    /// Request the SOCKS5 proxy to bind a listening TCP port for an incoming connection.
    pub async fn bind<P, T>(proxy: P, target: T) -> Result<Self>
    where
        P: ToSocketAddrs,
        T: IntoTargetAddr,
    {
        Self::bind_with_config(proxy, target, &ClientConfig::default()).await
    }

    pub async fn bind_with_config<P, T>(proxy: P, target: T, config: &ClientConfig) -> Result<Self>
    where
        P: ToSocketAddrs,
        T: IntoTargetAddr,
    {
        let fut = async {
            let stream = TcpStream::connect(proxy).await?;
            Self::bind_over_stream(stream, target, config).await
        };

        match config.timeout {
            Some(dur) => timeout(dur, fut).await.map_err(|_| ClientError::Timeout)?,
            None => fut.await,
        }
    }
}

impl<T> Socks5Listener<T>
where
    T: AsyncRead + AsyncWrite + Unpin,
{
    pub async fn bind_over_stream<A>(
        mut stream: T,
        target: A,
        config: &ClientConfig,
    ) -> Result<Self>
    where
        A: IntoTargetAddr,
    {
        authenticate(&mut stream, &config.auth).await?;
        let bound_addr =
            send_command(&mut stream, Command::Bind, target.into_target_addr()).await?;
        Ok(Self { stream, bound_addr })
    }

    /// The address on the proxy server that remote peers should connect to.
    pub fn bound_addr(&self) -> &TargetAddr {
        &self.bound_addr
    }

    /// Wait for the second SOCKS5 reply indicating a remote peer has connected.
    pub async fn accept(mut self) -> Result<(Socks5Stream<T>, TargetAddr)> {
        let reply = SocksReply::read_from(&mut self.stream).await?;
        if reply.reply != ReplyCode::Succeeded {
            return Err(ClientError::ServerReply(reply.reply));
        }
        let peer_addr = reply.bind_addr.clone();
        Ok((Socks5Stream::from_parts(self.stream, reply.bind_addr), peer_addr))
    }
}
