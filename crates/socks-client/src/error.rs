use socks_proto::{ProtocolError, ReplyCode};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, ClientError>;

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("protocol error: {0}")]
    Protocol(#[from] ProtocolError),

    #[error("SOCKS5 server rejected request: {0:?}")]
    ServerReply(ReplyCode),

    #[error("operation timed out")]
    Timeout,
}
