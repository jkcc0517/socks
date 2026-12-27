use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use socks_proto::{Command, IntoTargetAddr, TargetAddr};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpStream, ToSocketAddrs};
use tokio::time::timeout;

use crate::config::ClientConfig;
use crate::error::{ClientError, Result};
use crate::handshake::{authenticate, send_command};

/// A TCP stream tunneled through a SOCKS5 proxy (TCP CONNECT, 0x01).
#[derive(Debug)]
pub struct Socks5Stream<T = TcpStream> {
    inner: T,
    bind_addr: TargetAddr,
}

impl Socks5Stream<TcpStream> {
    /// Connect to `target` via the SOCKS5 `proxy` using default settings (NoAuth).
    pub async fn connect<P, T>(proxy: P, target: T) -> Result<Self>
    where
        P: ToSocketAddrs,
        T: IntoTargetAddr,
    {
        Self::connect_with_config(proxy, target, &ClientConfig::default()).await
    }

    /// Connect to `target` via the SOCKS5 `proxy` with custom [`ClientConfig`].
    pub async fn connect_with_config<P, T>(
        proxy: P,
        target: T,
        config: &ClientConfig,
    ) -> Result<Self>
    where
        P: ToSocketAddrs,
        T: IntoTargetAddr,
    {
        let fut = async {
            let stream = TcpStream::connect(proxy).await?;
            Self::connect_over_stream(stream, target, config).await
        };

        match config.timeout {
            Some(dur) => timeout(dur, fut).await.map_err(|_| ClientError::Timeout)?,
            None => fut.await,
        }
    }
}

impl<T> Socks5Stream<T>
where
    T: AsyncRead + AsyncWrite + Unpin,
{
    /// Perform a SOCKS5 CONNECT handshake over an existing async stream
    /// (useful for TLS or proxy chaining).
    pub async fn connect_over_stream<A>(
        mut stream: T,
        target: A,
        config: &ClientConfig,
    ) -> Result<Self>
    where
        A: IntoTargetAddr,
    {
        authenticate(&mut stream, &config.auth).await?;
        let bind_addr =
            send_command(&mut stream, Command::Connect, target.into_target_addr()).await?;
        Ok(Self {
            inner: stream,
            bind_addr,
        })
    }

    pub(crate) fn from_parts(inner: T, bind_addr: TargetAddr) -> Self {
        Self { inner, bind_addr }
    }

    pub fn bind_addr(&self) -> &TargetAddr {
        &self.bind_addr
    }

    pub fn into_inner(self) -> T {
        self.inner
    }

    pub fn get_ref(&self) -> &T {
        &self.inner
    }

    pub fn get_mut(&mut self) -> &mut T {
        &mut self.inner
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for Socks5Stream<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Socks5Stream<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
