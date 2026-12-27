use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::lookup_host;

use crate::consts::{ADDR_TYPE_DOMAIN, ADDR_TYPE_IPV4, ADDR_TYPE_IPV6};
use crate::error::{ProtocolError, Result};

/// Unified SOCKS5 target/bound address (IPv4, IPv6, or Domain + Port).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TargetAddr {
    Ip(SocketAddr),
    Domain(String, u16),
}

impl TargetAddr {
    pub fn port(&self) -> u16 {
        match self {
            TargetAddr::Ip(addr) => addr.port(),
            TargetAddr::Domain(_, port) => *port,
        }
    }

    pub fn unspecified_v4() -> Self {
        TargetAddr::Ip(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)))
    }

    /// Resolve to a concrete `SocketAddr` (performing DNS lookup if `Domain`).
    pub async fn resolve(&self) -> Result<SocketAddr> {
        match self {
            TargetAddr::Ip(addr) => Ok(*addr),
            TargetAddr::Domain(host, port) => {
                let mut addrs = lookup_host((host.as_str(), *port)).await?;
                addrs.next().ok_or_else(|| {
                    ProtocolError::Io(std::io::Error::new(
                        std::io::ErrorKind::AddrNotAvailable,
                        format!("failed to resolve domain: {host}:{port}"),
                    ))
                })
            }
        }
    }

    pub async fn read_from<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Self> {
        let atyp = reader.read_u8().await?;
        match atyp {
            ADDR_TYPE_IPV4 => {
                let mut octets = [0u8; 4];
                reader.read_exact(&mut octets).await?;
                let port = reader.read_u16().await?;
                Ok(TargetAddr::Ip(SocketAddr::V4(SocketAddrV4::new(
                    Ipv4Addr::from(octets),
                    port,
                ))))
            }
            ADDR_TYPE_IPV6 => {
                let mut octets = [0u8; 16];
                reader.read_exact(&mut octets).await?;
                let port = reader.read_u16().await?;
                Ok(TargetAddr::Ip(SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::from(octets),
                    port,
                    0,
                    0,
                ))))
            }
            ADDR_TYPE_DOMAIN => {
                let len = reader.read_u8().await? as usize;
                let mut buf = vec![0u8; len];
                reader.read_exact(&mut buf).await?;
                let domain = String::from_utf8(buf)?;
                let port = reader.read_u16().await?;
                Ok(TargetAddr::Domain(domain, port))
            }
            other => Err(ProtocolError::UnsupportedAddressType(other)),
        }
    }

    pub async fn write_to<W: AsyncWrite + Unpin>(&self, writer: &mut W) -> Result<()> {
        let bytes = self.to_bytes()?;
        writer.write_all(&bytes).await?;
        Ok(())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut buf = Vec::with_capacity(24);
        match self {
            TargetAddr::Ip(SocketAddr::V4(v4)) => {
                buf.push(ADDR_TYPE_IPV4);
                buf.extend_from_slice(&v4.ip().octets());
                buf.extend_from_slice(&v4.port().to_be_bytes());
            }
            TargetAddr::Ip(SocketAddr::V6(v6)) => {
                buf.push(ADDR_TYPE_IPV6);
                buf.extend_from_slice(&v6.ip().octets());
                buf.extend_from_slice(&v6.port().to_be_bytes());
            }
            TargetAddr::Domain(domain, port) => {
                let bytes = domain.as_bytes();
                if bytes.len() > 255 {
                    return Err(ProtocolError::FieldTooLong(bytes.len()));
                }
                buf.push(ADDR_TYPE_DOMAIN);
                buf.push(bytes.len() as u8);
                buf.extend_from_slice(bytes);
                buf.extend_from_slice(&port.to_be_bytes());
            }
        }
        Ok(buf)
    }

    /// Parse from a byte slice, returning `(TargetAddr, bytes_consumed)`.
    pub fn from_bytes(bytes: &[u8]) -> Result<(Self, usize)> {
        if bytes.is_empty() {
            return Err(ProtocolError::InvalidPacket("empty address"));
        }
        match bytes[0] {
            ADDR_TYPE_IPV4 => {
                if bytes.len() < 7 {
                    return Err(ProtocolError::InvalidPacket("truncated IPv4 address"));
                }
                let ip = Ipv4Addr::new(bytes[1], bytes[2], bytes[3], bytes[4]);
                let port = u16::from_be_bytes([bytes[5], bytes[6]]);
                Ok((TargetAddr::Ip(SocketAddr::new(IpAddr::V4(ip), port)), 7))
            }
            ADDR_TYPE_IPV6 => {
                if bytes.len() < 19 {
                    return Err(ProtocolError::InvalidPacket("truncated IPv6 address"));
                }
                let mut octets = [0u8; 16];
                octets.copy_from_slice(&bytes[1..17]);
                let ip = Ipv6Addr::from(octets);
                let port = u16::from_be_bytes([bytes[17], bytes[18]]);
                Ok((TargetAddr::Ip(SocketAddr::new(IpAddr::V6(ip), port)), 19))
            }
            ADDR_TYPE_DOMAIN => {
                if bytes.len() < 2 {
                    return Err(ProtocolError::InvalidPacket("truncated domain length"));
                }
                let len = bytes[1] as usize;
                let total = 2 + len + 2;
                if bytes.len() < total {
                    return Err(ProtocolError::InvalidPacket("truncated domain address"));
                }
                let domain = String::from_utf8(bytes[2..2 + len].to_vec())?;
                let port = u16::from_be_bytes([bytes[2 + len], bytes[3 + len]]);
                Ok((TargetAddr::Domain(domain, port), total))
            }
            other => Err(ProtocolError::UnsupportedAddressType(other)),
        }
    }
}

impl fmt::Display for TargetAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TargetAddr::Ip(addr) => write!(f, "{addr}"),
            TargetAddr::Domain(host, port) => write!(f, "{host}:{port}"),
        }
    }
}

impl From<SocketAddr> for TargetAddr {
    fn from(addr: SocketAddr) -> Self {
        TargetAddr::Ip(addr)
    }
}

impl From<(IpAddr, u16)> for TargetAddr {
    fn from((ip, port): (IpAddr, u16)) -> Self {
        TargetAddr::Ip(SocketAddr::new(ip, port))
    }
}

impl From<(Ipv4Addr, u16)> for TargetAddr {
    fn from((ip, port): (Ipv4Addr, u16)) -> Self {
        TargetAddr::Ip(SocketAddr::V4(SocketAddrV4::new(ip, port)))
    }
}

impl From<(String, u16)> for TargetAddr {
    fn from((host, port): (String, u16)) -> Self {
        if let Ok(ip) = host.parse::<IpAddr>() {
            TargetAddr::Ip(SocketAddr::new(ip, port))
        } else {
            TargetAddr::Domain(host, port)
        }
    }
}

impl From<(&str, u16)> for TargetAddr {
    fn from((host, port): (&str, u16)) -> Self {
        if let Ok(ip) = host.parse::<IpAddr>() {
            TargetAddr::Ip(SocketAddr::new(ip, port))
        } else {
            TargetAddr::Domain(host.to_string(), port)
        }
    }
}

/// Convenience trait so callers can pass `SocketAddr`, `("example.com", 80)`, or `TargetAddr`.
pub trait IntoTargetAddr {
    fn into_target_addr(self) -> TargetAddr;
}

impl<T: Into<TargetAddr>> IntoTargetAddr for T {
    fn into_target_addr(self) -> TargetAddr {
        self.into()
    }
}
