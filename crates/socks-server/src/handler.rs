use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use log::{debug, info, warn};
use socks_proto::{
    Command, MethodRequest, ReplyCode, SocksReply, SocksRequest, TargetAddr, UdpHeader,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::time::timeout;

use crate::auth::Authenticator;
use crate::error::{Result, ServerError};

pub async fn handle_connection<A: Authenticator>(
    mut stream: TcpStream,
    peer_addr: SocketAddr,
    auth: Arc<A>,
    handshake_timeout: Duration,
) -> Result<()> {
    let local_addr = stream.local_addr()?;

    // 1. Method negotiation & authentication
    let method_req = timeout(handshake_timeout, MethodRequest::read_from(&mut stream))
        .await
        .map_err(|_| ServerError::Timeout)??;

    timeout(handshake_timeout, auth.authenticate(&mut stream, &method_req))
        .await
        .map_err(|_| ServerError::Timeout)??;

    // 2. Read command request
    let request = match timeout(handshake_timeout, SocksRequest::read_from(&mut stream)).await {
        Ok(Ok(req)) => req,
        Ok(Err(e)) => {
            let _ = SocksReply::failed(e.to_reply_code())
                .write_to(&mut stream)
                .await;
            return Err(ServerError::Protocol(e));
        }
        Err(_) => return Err(ServerError::Timeout),
    };

    debug!(
        "peer={} cmd={:?} target={}",
        peer_addr, request.command, request.target
    );

    match request.command {
        Command::Connect => handle_connect(stream, request.target, handshake_timeout).await,
        Command::Bind => handle_bind(stream, local_addr, handshake_timeout).await,
        Command::UdpAssociate => handle_udp_associate(stream, local_addr).await,
    }
}

async fn handle_connect(
    mut client: TcpStream,
    target: TargetAddr,
    connect_timeout: Duration,
) -> Result<()> {
    let target_addr = match timeout(connect_timeout, target.resolve()).await {
        Ok(Ok(addr)) => addr,
        Ok(Err(e)) => {
            let _ = SocksReply::failed(e.to_reply_code())
                .write_to(&mut client)
                .await;
            return Err(ServerError::Protocol(e));
        }
        Err(_) => {
            let _ = SocksReply::failed(ReplyCode::TtlExpired)
                .write_to(&mut client)
                .await;
            return Err(ServerError::Timeout);
        }
    };

    let mut outbound = match timeout(connect_timeout, TcpStream::connect(target_addr)).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            let _ = SocksReply::failed(ReplyCode::from_io_error(&e))
                .write_to(&mut client)
                .await;
            return Err(ServerError::Io(e));
        }
        Err(_) => {
            let _ = SocksReply::failed(ReplyCode::TtlExpired)
                .write_to(&mut client)
                .await;
            return Err(ServerError::Timeout);
        }
    };

    let bound = outbound
        .local_addr()
        .map(TargetAddr::Ip)
        .unwrap_or_else(|_| TargetAddr::unspecified_v4());
    SocksReply::succeeded(bound).write_to(&mut client).await?;
    client.flush().await?;

    match tokio::io::copy_bidirectional(&mut client, &mut outbound).await {
        Ok((up, down)) => info!("TCP connect closed (up={up}B, down={down}B)"),
        Err(e) => debug!("TCP connect transfer ended with error: {e}"),
    }

    Ok(())
}

async fn handle_bind(
    mut client: TcpStream,
    local_addr: SocketAddr,
    accept_timeout: Duration,
) -> Result<()> {
    let bind_ip = local_addr.ip();
    let listener = match TcpListener::bind(SocketAddr::new(bind_ip, 0)).await {
        Ok(l) => l,
        Err(e) => {
            let _ = SocksReply::failed(ReplyCode::from_io_error(&e))
                .write_to(&mut client)
                .await;
            return Err(ServerError::Io(e));
        }
    };

    let bound_addr = listener.local_addr()?;
    // First reply: notify client of the bound listening address.
    SocksReply::succeeded(TargetAddr::Ip(bound_addr))
        .write_to(&mut client)
        .await?;
    client.flush().await?;

    // Wait for incoming remote connection.
    let (mut remote, remote_peer) = match timeout(accept_timeout, listener.accept()).await {
        Ok(Ok(pair)) => pair,
        Ok(Err(e)) => {
            let _ = SocksReply::failed(ReplyCode::from_io_error(&e))
                .write_to(&mut client)
                .await;
            return Err(ServerError::Io(e));
        }
        Err(_) => {
            let _ = SocksReply::failed(ReplyCode::TtlExpired)
                .write_to(&mut client)
                .await;
            return Err(ServerError::Timeout);
        }
    };

    // Second reply: notify client of the connected remote peer.
    SocksReply::succeeded(TargetAddr::Ip(remote_peer))
        .write_to(&mut client)
        .await?;
    client.flush().await?;

    match tokio::io::copy_bidirectional(&mut client, &mut remote).await {
        Ok((up, down)) => info!("TCP bind closed (up={up}B, down={down}B)"),
        Err(e) => debug!("TCP bind transfer ended with error: {e}"),
    }

    Ok(())
}

async fn handle_udp_associate(mut client: TcpStream, local_addr: SocketAddr) -> Result<()> {
    let client_socket = UdpSocket::bind(SocketAddr::new(local_addr.ip(), 0)).await?;
    let outbound_bind = if local_addr.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let outbound_socket = UdpSocket::bind(outbound_bind).await?;

    let relay_addr = client_socket.local_addr()?;
    SocksReply::succeeded(TargetAddr::Ip(relay_addr))
        .write_to(&mut client)
        .await?;
    client.flush().await?;

    let mut client_buf = vec![0u8; 65535];
    let mut outbound_buf = vec![0u8; 65535];
    let mut ctrl_buf = [0u8; 16];
    let mut last_client_udp: Option<SocketAddr> = None;

    loop {
        tokio::select! {
            // Keep-alive check: per RFC 1928, UDP association terminates when TCP control closes.
            res = client.read(&mut ctrl_buf) => {
                match res {
                    Ok(0) | Err(_) => {
                        debug!("UDP associate TCP control connection closed");
                        break;
                    }
                    Ok(_) => {}
                }
            }
            // Client -> Target
            res = client_socket.recv_from(&mut client_buf) => {
                let (n, src) = res?;
                last_client_udp = Some(src);
                match UdpHeader::decode_datagram(&client_buf[..n]) {
                    Ok((header, payload)) => {
                        match header.target.resolve().await {
                            Ok(dst) => {
                                if let Err(e) = outbound_socket.send_to(payload, dst).await {
                                    warn!("UDP forward to {dst} failed: {e}");
                                }
                            }
                            Err(e) => warn!("UDP target resolve failed: {e}"),
                        }
                    }
                    Err(e) => warn!("invalid UDP datagram from {src}: {e}"),
                }
            }
            // Target -> Client
            res = outbound_socket.recv_from(&mut outbound_buf) => {
                let (n, src) = res?;
                if let Some(client_udp) = last_client_udp {
                    let header = UdpHeader::new(TargetAddr::Ip(src));
                    if let Ok(packet) = header.encode_datagram(&outbound_buf[..n]) {
                        let _ = client_socket.send_to(&packet, client_udp).await;
                    }
                }
            }
        }
    }

    Ok(())
}
