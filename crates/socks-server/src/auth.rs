use async_trait::async_trait;
use socks_proto::{
    AuthMethod, MethodReply, MethodRequest, ProtocolError, UserPassReply, UserPassRequest,
};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

use crate::error::{Result, ServerError};

#[async_trait]
pub trait Authenticator: Send + Sync + 'static {
    async fn authenticate<T>(&self, stream: &mut T, req: &MethodRequest) -> Result<()>
    where
        T: AsyncRead + AsyncWrite + Unpin + Send;
}

/// Accepts `AuthMethod::NoAuth` without credentials.
#[derive(Debug, Default, Clone)]
pub struct NoAuth;

#[async_trait]
impl Authenticator for NoAuth {
    async fn authenticate<T>(&self, stream: &mut T, req: &MethodRequest) -> Result<()>
    where
        T: AsyncRead + AsyncWrite + Unpin + Send,
    {
        if req.contains(AuthMethod::NoAuth) {
            MethodReply::new(AuthMethod::NoAuth).write_to(stream).await?;
            stream.flush().await?;
            Ok(())
        } else {
            MethodReply::new(AuthMethod::NoAcceptable)
                .write_to(stream)
                .await?;
            stream.flush().await?;
            Err(ServerError::Protocol(ProtocolError::NoAcceptableAuthMethod))
        }
    }
}

/// RFC 1929 Username/Password authenticator.
#[derive(Debug, Clone)]
pub struct UserPassAuth {
    username: String,
    password: String,
}

impl UserPassAuth {
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            username: username.into(),
            password: password.into(),
        }
    }
}

#[async_trait]
impl Authenticator for UserPassAuth {
    async fn authenticate<T>(&self, stream: &mut T, req: &MethodRequest) -> Result<()>
    where
        T: AsyncRead + AsyncWrite + Unpin + Send,
    {
        if !req.contains(AuthMethod::UsernamePassword) {
            MethodReply::new(AuthMethod::NoAcceptable)
                .write_to(stream)
                .await?;
            stream.flush().await?;
            return Err(ServerError::Protocol(ProtocolError::NoAcceptableAuthMethod));
        }

        MethodReply::new(AuthMethod::UsernamePassword)
            .write_to(stream)
            .await?;
        stream.flush().await?;

        let creds = UserPassRequest::read_from(stream).await?;
        if creds.username == self.username && creds.password == self.password {
            UserPassReply::succeeded().write_to(stream).await?;
            stream.flush().await?;
            Ok(())
        } else {
            UserPassReply::failed().write_to(stream).await?;
            stream.flush().await?;
            Err(ServerError::Protocol(ProtocolError::AuthenticationFailed))
        }
    }
}
