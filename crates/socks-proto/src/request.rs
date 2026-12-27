use std::io::ErrorKind;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::address::TargetAddr;
use crate::consts::*;
use crate::error::{ProtocolError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Connect,
    Bind,
    UdpAssociate,
}

impl TryFrom<u8> for Command {
    type Error = ProtocolError;

    fn try_from(v: u8) -> Result<Self> {
        match v {
            CMD_TCP_CONNECT => Ok(Command::Connect),
            CMD_TCP_BIND => Ok(Command::Bind),
            CMD_UDP_ASSOCIATE => Ok(Command::UdpAssociate),
            other => Err(ProtocolError::UnsupportedCommand(other)),
        }
    }
}

impl From<Command> for u8 {
    fn from(cmd: Command) -> Self {
        match cmd {
            Command::Connect => CMD_TCP_CONNECT,
            Command::Bind => CMD_TCP_BIND,
            Command::UdpAssociate => CMD_UDP_ASSOCIATE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyCode {
    Succeeded,
    GeneralFailure,
    ConnectionNotAllowed,
    NetworkUnreachable,
    HostUnreachable,
    ConnectionRefused,
    TtlExpired,
    CommandNotSupported,
    AddressTypeNotSupported,
    Unassigned(u8),
}

impl ReplyCode {
    pub fn from_io_error(err: &std::io::Error) -> Self {
        match err.kind() {
            ErrorKind::ConnectionRefused => ReplyCode::ConnectionRefused,
            ErrorKind::PermissionDenied => ReplyCode::ConnectionNotAllowed,
            ErrorKind::TimedOut => ReplyCode::TtlExpired,
            _ => ReplyCode::GeneralFailure,
        }
    }
}

impl From<u8> for ReplyCode {
    fn from(v: u8) -> Self {
        match v {
            REPLY_SUCCEEDED => ReplyCode::Succeeded,
            REPLY_GENERAL_FAILURE => ReplyCode::GeneralFailure,
            REPLY_CONNECTION_NOT_ALLOWED => ReplyCode::ConnectionNotAllowed,
            REPLY_NETWORK_UNREACHABLE => ReplyCode::NetworkUnreachable,
            REPLY_HOST_UNREACHABLE => ReplyCode::HostUnreachable,
            REPLY_CONNECTION_REFUSED => ReplyCode::ConnectionRefused,
            REPLY_TTL_EXPIRED => ReplyCode::TtlExpired,
            REPLY_COMMAND_NOT_SUPPORTED => ReplyCode::CommandNotSupported,
            REPLY_ADDRESS_TYPE_NOT_SUPPORTED => ReplyCode::AddressTypeNotSupported,
            other => ReplyCode::Unassigned(other),
        }
    }
}

impl From<ReplyCode> for u8 {
    fn from(rep: ReplyCode) -> Self {
        match rep {
            ReplyCode::Succeeded => REPLY_SUCCEEDED,
            ReplyCode::GeneralFailure => REPLY_GENERAL_FAILURE,
            ReplyCode::ConnectionNotAllowed => REPLY_CONNECTION_NOT_ALLOWED,
            ReplyCode::NetworkUnreachable => REPLY_NETWORK_UNREACHABLE,
            ReplyCode::HostUnreachable => REPLY_HOST_UNREACHABLE,
            ReplyCode::ConnectionRefused => REPLY_CONNECTION_REFUSED,
            ReplyCode::TtlExpired => REPLY_TTL_EXPIRED,
            ReplyCode::CommandNotSupported => REPLY_COMMAND_NOT_SUPPORTED,
            ReplyCode::AddressTypeNotSupported => REPLY_ADDRESS_TYPE_NOT_SUPPORTED,
            ReplyCode::Unassigned(v) => v,
        }
    }
}

/// Client -> Server: SOCKS5 command request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocksRequest {
    pub command: Command,
    pub target: TargetAddr,
}

impl SocksRequest {
    pub fn new(command: Command, target: TargetAddr) -> Self {
        Self { command, target }
    }

    pub async fn read_from<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Self> {
        let mut header = [0u8; 3];
        reader.read_exact(&mut header).await?;
        if header[0] != SOCKS5_VERSION {
            return Err(ProtocolError::UnsupportedVersion(header[0]));
        }
        let command = Command::try_from(header[1])?;
        let target = TargetAddr::read_from(reader).await?;
        Ok(Self { command, target })
    }

    pub async fn write_to<W: AsyncWrite + Unpin>(&self, writer: &mut W) -> Result<()> {
        let mut buf = vec![SOCKS5_VERSION, u8::from(self.command), 0x00];
        buf.extend_from_slice(&self.target.to_bytes()?);
        writer.write_all(&buf).await?;
        Ok(())
    }
}

/// Server -> Client: SOCKS5 command reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocksReply {
    pub reply: ReplyCode,
    pub bind_addr: TargetAddr,
}

impl SocksReply {
    pub fn new(reply: ReplyCode, bind_addr: TargetAddr) -> Self {
        Self { reply, bind_addr }
    }

    pub fn succeeded(bind_addr: TargetAddr) -> Self {
        Self::new(ReplyCode::Succeeded, bind_addr)
    }

    pub fn failed(reply: ReplyCode) -> Self {
        Self::new(reply, TargetAddr::unspecified_v4())
    }

    pub async fn read_from<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Self> {
        let mut header = [0u8; 3];
        reader.read_exact(&mut header).await?;
        if header[0] != SOCKS5_VERSION {
            return Err(ProtocolError::UnsupportedVersion(header[0]));
        }
        let reply = ReplyCode::from(header[1]);
        let bind_addr = TargetAddr::read_from(reader).await?;
        Ok(Self { reply, bind_addr })
    }

    pub async fn write_to<W: AsyncWrite + Unpin>(&self, writer: &mut W) -> Result<()> {
        let mut buf = vec![SOCKS5_VERSION, u8::from(self.reply), 0x00];
        buf.extend_from_slice(&self.bind_addr.to_bytes()?);
        writer.write_all(&buf).await?;
        Ok(())
    }
}
