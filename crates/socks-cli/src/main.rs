use std::sync::Arc;

use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use log::info;
use socks_client::{ClientConfig, Socks5Datagram, Socks5Listener, Socks5Stream, TargetAddr};
use socks_server::{ServerConfig, Socks5Server, UserPassAuth};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig as RustlsClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;

#[derive(Parser, Debug)]
#[command(name = "socks", version, about = "Modular SOCKS5 server & client CLI")]
struct Cli {
    /// Enable verbose debug logging
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Start the SOCKS5 proxy server
    Server {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 1080)]
        port: u16,
        #[arg(long)]
        username: Option<String>,
        #[arg(long)]
        password: Option<String>,
    },
    /// Open an interactive TCP connection through a SOCKS5 proxy (TCP CONNECT)
    Connect {
        #[arg(long, default_value = "127.0.0.1:1080")]
        proxy: String,
        /// Target in host:port format
        target: String,
        #[arg(long)]
        username: Option<String>,
        #[arg(long)]
        password: Option<String>,
    },
    /// Send an HTTP/1.1 GET request (http:// or https://) through a SOCKS5 proxy
    Curl {
        #[arg(long, default_value = "127.0.0.1:1080")]
        proxy: String,
        /// HTTP or HTTPS URL (e.g. https://example.com/)
        url: String,
        #[arg(long)]
        username: Option<String>,
        #[arg(long)]
        password: Option<String>,
    },
    /// Send a UDP datagram and wait for a reply via SOCKS5 (UDP ASSOCIATE)
    Udp {
        #[arg(long, default_value = "127.0.0.1:1080")]
        proxy: String,
        /// Target in host:port format
        target: String,
        /// Payload text to send
        message: String,
        #[arg(long)]
        username: Option<String>,
        #[arg(long)]
        password: Option<String>,
    },
    /// Request the SOCKS5 proxy to bind a TCP port and wait for an incoming connection (TCP BIND)
    Bind {
        #[arg(long, default_value = "127.0.0.1:1080")]
        proxy: String,
        #[arg(long)]
        username: Option<String>,
        #[arg(long)]
        password: Option<String>,
    },
}

fn build_client_config(username: Option<String>, password: Option<String>) -> ClientConfig {
    let mut cfg = ClientConfig::default();
    if let (Some(u), Some(p)) = (username, password) {
        cfg = cfg.with_password(u, p);
    }
    cfg
}

fn parse_host_port(s: &str) -> Result<TargetAddr> {
    let (host, port_str) = s
        .rsplit_once(':')
        .ok_or_else(|| anyhow!("expected host:port, got '{s}'"))?;
    let port: u16 = port_str.parse()?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    Ok(TargetAddr::from((host, port)))
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    let env =
        env_logger::Env::default().filter_or("RUST_LOG", if cli.verbose { "debug" } else { "info" });
    env_logger::Builder::from_env(env).init();

    match cli.command {
        Commands::Server {
            host,
            port,
            username,
            password,
        } => {
            let addr = format!("{host}:{port}");
            match (username, password) {
                (Some(u), Some(p)) => {
                    info!("Starting SOCKS5 server with Username/Password auth on {addr}");
                    let server =
                        Socks5Server::bind_with_auth(&addr, UserPassAuth::new(u, p), ServerConfig::default())
                            .await?;
                    server.serve().await?;
                }
                _ => {
                    info!("Starting SOCKS5 server (NoAuth) on {addr}");
                    let server = Socks5Server::bind(&addr).await?;
                    server.serve().await?;
                }
            }
        }
        Commands::Connect {
            proxy,
            target,
            username,
            password,
        } => {
            let target_addr = parse_host_port(&target)?;
            let cfg = build_client_config(username, password);
            let stream = Socks5Stream::connect_with_config(&proxy, target_addr, &cfg).await?;
            info!("Connected to {target} via {proxy}");

            let mut stdin = tokio::io::stdin();
            let mut stdout = tokio::io::stdout();
            let (mut reader, mut writer) = tokio::io::split(stream);

            let to_remote = tokio::io::copy(&mut stdin, &mut writer);
            let from_remote = tokio::io::copy(&mut reader, &mut stdout);
            tokio::select! {
                _ = to_remote => {}
                _ = from_remote => {}
            }
        }
        Commands::Curl {
            proxy,
            url,
            username,
            password,
        } => {
            let (is_https, stripped) = if let Some(rest) = url.strip_prefix("https://") {
                (true, rest)
            } else if let Some(rest) = url.strip_prefix("http://") {
                (false, rest)
            } else {
                return Err(anyhow!("URL must start with http:// or https://"));
            };

            let (authority, path) = match stripped.split_once('/') {
                Some((a, p)) => (a, format!("/{p}")),
                None => (stripped, "/".to_string()),
            };
            let default_port = if is_https { 443 } else { 80 };
            let (host, port) = match authority.rsplit_once(':') {
                Some((h, p)) => (h, p.parse::<u16>()?),
                None => (authority, default_port),
            };

            let cfg = build_client_config(username, password);
            let stream = Socks5Stream::connect_with_config(&proxy, (host, port), &cfg).await?;

            let req = format!(
                "GET {path} HTTP/1.1\r\nHost: {authority}\r\nUser-Agent: socks-cli\r\nConnection: close\r\n\r\n"
            );

            let mut resp = Vec::new();
            if is_https {
                let mut root_store = RootCertStore::empty();
                root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
                let tls_cfg = RustlsClientConfig::builder()
                    .with_root_certificates(root_store)
                    .with_no_client_auth();
                let connector = TlsConnector::from(Arc::new(tls_cfg));
                let server_name = ServerName::try_from(host.to_string())
                    .map_err(|_| anyhow!("invalid TLS server name: {host}"))?;
                let mut tls_stream = connector.connect(server_name, stream).await?;
                tls_stream.write_all(req.as_bytes()).await?;
                tls_stream.flush().await?;
                tls_stream.read_to_end(&mut resp).await?;
            } else {
                let mut stream = stream;
                stream.write_all(req.as_bytes()).await?;
                stream.flush().await?;
                stream.read_to_end(&mut resp).await?;
            }

            print!("{}", String::from_utf8_lossy(&resp));
        }
        Commands::Udp {
            proxy,
            target,
            message,
            username,
            password,
        } => {
            let target_addr = parse_host_port(&target)?;
            let cfg = build_client_config(username, password);
            let datagram = Socks5Datagram::bind_with_config(&proxy, &cfg).await?;
            datagram.send_to(message.as_bytes(), target_addr).await?;

            let mut buf = vec![0u8; 65535];
            let (n, src) = datagram.recv_from(&mut buf).await?;
            println!("Reply from {src}: {}", String::from_utf8_lossy(&buf[..n]));
        }
        Commands::Bind {
            proxy,
            username,
            password,
        } => {
            let cfg = build_client_config(username, password);
            let listener =
                Socks5Listener::bind_with_config(&proxy, TargetAddr::unspecified_v4(), &cfg)
                    .await?;
            println!("Proxy listening on {}", listener.bound_addr());
            let (stream, peer) = listener.accept().await?;
            println!("Accepted connection from {peer}");

            let mut stdin = tokio::io::stdin();
            let mut stdout = tokio::io::stdout();
            let (mut reader, mut writer) = tokio::io::split(stream);
            tokio::select! {
                _ = tokio::io::copy(&mut stdin, &mut writer) => {}
                _ = tokio::io::copy(&mut reader, &mut stdout) => {}
            }
        }
    }

    Ok(())
}
