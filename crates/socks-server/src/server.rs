use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use log::{error, info};
use tokio::net::{TcpListener, ToSocketAddrs};
use tokio::sync::watch;

use crate::auth::{Authenticator, NoAuth};
use crate::error::Result;
use crate::handler::handle_connection;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub handshake_timeout: Duration,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            handshake_timeout: Duration::from_secs(30),
        }
    }
}

/// Handle to gracefully shut down a running [`Socks5Server`].
#[derive(Debug, Clone)]
pub struct ServerHandle {
    shutdown_tx: watch::Sender<bool>,
}

impl ServerHandle {
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

pub struct Socks5Server<A: Authenticator = NoAuth> {
    listener: TcpListener,
    auth: Arc<A>,
    config: ServerConfig,
    shutdown_tx: watch::Sender<bool>,
    shutdown_rx: watch::Receiver<bool>,
}

impl Socks5Server<NoAuth> {
    pub async fn bind<T: ToSocketAddrs>(addr: T) -> Result<Self> {
        Self::bind_with_auth(addr, NoAuth, ServerConfig::default()).await
    }
}

impl<A: Authenticator> Socks5Server<A> {
    pub async fn bind_with_auth<T: ToSocketAddrs>(
        addr: T,
        auth: A,
        config: ServerConfig,
    ) -> Result<Self> {
        let listener = TcpListener::bind(addr).await?;
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        Ok(Self {
            listener,
            auth: Arc::new(auth),
            config,
            shutdown_tx,
            shutdown_rx,
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr> {
        Ok(self.listener.local_addr()?)
    }

    pub fn handle(&self) -> ServerHandle {
        ServerHandle {
            shutdown_tx: self.shutdown_tx.clone(),
        }
    }

    pub async fn serve(mut self) -> Result<()> {
        let local = self.listener.local_addr()?;
        info!("SOCKS5 server listening on {local}");

        loop {
            tokio::select! {
                _ = self.shutdown_rx.changed() => {
                    if *self.shutdown_rx.borrow() {
                        info!("SOCKS5 server shutting down");
                        break;
                    }
                }
                accept_res = self.listener.accept() => {
                    match accept_res {
                        Ok((stream, peer_addr)) => {
                            let auth = self.auth.clone();
                            let timeout = self.config.handshake_timeout;
                            tokio::spawn(async move {
                                if let Err(e) = handle_connection(stream, peer_addr, auth, timeout).await {
                                    error!("connection from {peer_addr} failed: {e}");
                                }
                            });
                        }
                        Err(e) => {
                            error!("accept error: {e}");
                        }
                    }
                }
            }
        }

        Ok(())
    }
}
