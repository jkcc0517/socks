use socks_proto::{
    AuthMethod, Command, MethodReply, MethodRequest, ProtocolError, ReplyCode, SocksReply,
    SocksRequest, TargetAddr, UserPassReply, UserPassRequest,
};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

use crate::config::AuthConfig;
use crate::error::{ClientError, Result};

/// Perform SOCKS5 method negotiation and optional RFC 1929 authentication.
pub async fn authenticate<T>(stream: &mut T, auth: &AuthConfig) -> Result<()>
where
    T: AsyncRead + AsyncWrite + Unpin,
{
    let methods = match auth {
        AuthConfig::None => vec![AuthMethod::NoAuth],
        AuthConfig::UsernamePassword { .. } => {
            vec![AuthMethod::NoAuth, AuthMethod::UsernamePassword]
        }
    };

    MethodRequest::new(methods).write_to(stream).await?;
    stream.flush().await?;

    let reply = MethodReply::read_from(stream).await?;
    match reply.method {
        AuthMethod::NoAuth => Ok(()),
        AuthMethod::UsernamePassword => match auth {
            AuthConfig::UsernamePassword { username, password } => {
                UserPassRequest::new(username.clone(), password.clone())
                    .write_to(stream)
                    .await?;
                stream.flush().await?;
                let auth_reply = UserPassReply::read_from(stream).await?;
                if auth_reply.is_success() {
                    Ok(())
                } else {
                    Err(ClientError::Protocol(ProtocolError::AuthenticationFailed))
                }
            }
            AuthConfig::None => Err(ClientError::Protocol(ProtocolError::NoAcceptableAuthMethod)),
        },
        _ => Err(ClientError::Protocol(ProtocolError::NoAcceptableAuthMethod)),
    }
}

/// Send a SOCKS5 command request and read the server's reply.
pub async fn send_command<T>(
    stream: &mut T,
    command: Command,
    target: TargetAddr,
) -> Result<TargetAddr>
where
    T: AsyncRead + AsyncWrite + Unpin,
{
    SocksRequest::new(command, target).write_to(stream).await?;
    stream.flush().await?;

    let reply = SocksReply::read_from(stream).await?;
    if reply.reply != ReplyCode::Succeeded {
        return Err(ClientError::ServerReply(reply.reply));
    }
    Ok(reply.bind_addr)
}
