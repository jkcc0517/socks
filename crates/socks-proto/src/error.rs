use crate::request::ReplyCode;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, ProtocolError>;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("unsupported SOCKS version: {0:#04x}")]
    UnsupportedVersion(u8),

    #[error("unsupported authentication version: {0:#04x}")]
    UnsupportedAuthVersion(u8),

    #[error("unsupported command: {0:#04x}")]
    UnsupportedCommand(u8),

    #[error("unsupported address type: {0:#04x}")]
    UnsupportedAddressType(u8),

    #[error("invalid UTF-8 in domain or credentials: {0}")]
    InvalidUtf8(#[from] std::string::FromUtf8Error),

    #[error("field too long (max 255 bytes): {0}")]
    FieldTooLong(usize),

    #[error("invalid packet: {0}")]
    InvalidPacket(&'static str),

    #[error("UDP fragmentation is not supported (frag={0})")]
    FragmentationNotSupported(u8),

    #[error("SOCKS5 server returned error reply: {0:?}")]
    ReplyError(ReplyCode),

    #[error("no acceptable authentication method")]
    NoAcceptableAuthMethod,

    #[error("authentication failed")]
    AuthenticationFailed,
}

impl ProtocolError {
    pub fn to_reply_code(&self) -> ReplyCode {
        match self {
            ProtocolError::UnsupportedCommand(_) => ReplyCode::CommandNotSupported,
            ProtocolError::UnsupportedAddressType(_) => ReplyCode::AddressTypeNotSupported,
            ProtocolError::Io(e) => ReplyCode::from_io_error(e),
            _ => ReplyCode::GeneralFailure,
        }
    }
}
