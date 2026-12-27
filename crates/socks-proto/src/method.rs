use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::consts::{
    AUTH_METHOD_GSSAPI, AUTH_METHOD_NONE, AUTH_METHOD_NOT_ACCEPTABLE, AUTH_METHOD_PASSWORD,
    SOCKS5_VERSION, USERPASS_AUTH_SUCCESS, USERPASS_AUTH_VERSION,
};
use crate::error::{ProtocolError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMethod {
    NoAuth,
    GssApi,
    UsernamePassword,
    Private(u8),
    NoAcceptable,
}

impl From<u8> for AuthMethod {
    fn from(v: u8) -> Self {
        match v {
            AUTH_METHOD_NONE => AuthMethod::NoAuth,
            AUTH_METHOD_GSSAPI => AuthMethod::GssApi,
            AUTH_METHOD_PASSWORD => AuthMethod::UsernamePassword,
            AUTH_METHOD_NOT_ACCEPTABLE => AuthMethod::NoAcceptable,
            other => AuthMethod::Private(other),
        }
    }
}

impl From<AuthMethod> for u8 {
    fn from(m: AuthMethod) -> Self {
        match m {
            AuthMethod::NoAuth => AUTH_METHOD_NONE,
            AuthMethod::GssApi => AUTH_METHOD_GSSAPI,
            AuthMethod::UsernamePassword => AUTH_METHOD_PASSWORD,
            AuthMethod::Private(v) => v,
            AuthMethod::NoAcceptable => AUTH_METHOD_NOT_ACCEPTABLE,
        }
    }
}

/// Client -> Server: greeting / method selection request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodRequest {
    pub methods: Vec<AuthMethod>,
}

impl MethodRequest {
    pub fn new(methods: Vec<AuthMethod>) -> Self {
        Self { methods }
    }

    pub fn contains(&self, method: AuthMethod) -> bool {
        self.methods.contains(&method)
    }

    pub async fn read_from<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Self> {
        let ver = reader.read_u8().await?;
        if ver != SOCKS5_VERSION {
            return Err(ProtocolError::UnsupportedVersion(ver));
        }
        let n_methods = reader.read_u8().await? as usize;
        let mut raw = vec![0u8; n_methods];
        reader.read_exact(&mut raw).await?;
        let methods = raw.into_iter().map(AuthMethod::from).collect();
        Ok(Self { methods })
    }

    pub async fn write_to<W: AsyncWrite + Unpin>(&self, writer: &mut W) -> Result<()> {
        if self.methods.len() > 255 {
            return Err(ProtocolError::FieldTooLong(self.methods.len()));
        }
        let mut buf = Vec::with_capacity(2 + self.methods.len());
        buf.push(SOCKS5_VERSION);
        buf.push(self.methods.len() as u8);
        for &m in &self.methods {
            buf.push(u8::from(m));
        }
        writer.write_all(&buf).await?;
        Ok(())
    }
}

/// Server -> Client: chosen authentication method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MethodReply {
    pub method: AuthMethod,
}

impl MethodReply {
    pub fn new(method: AuthMethod) -> Self {
        Self { method }
    }

    pub async fn read_from<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Self> {
        let mut buf = [0u8; 2];
        reader.read_exact(&mut buf).await?;
        if buf[0] != SOCKS5_VERSION {
            return Err(ProtocolError::UnsupportedVersion(buf[0]));
        }
        Ok(Self {
            method: AuthMethod::from(buf[1]),
        })
    }

    pub async fn write_to<W: AsyncWrite + Unpin>(&self, writer: &mut W) -> Result<()> {
        writer
            .write_all(&[SOCKS5_VERSION, u8::from(self.method)])
            .await?;
        Ok(())
    }
}

/// RFC 1929 Username/Password subnegotiation request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserPassRequest {
    pub username: String,
    pub password: String,
}

impl UserPassRequest {
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            username: username.into(),
            password: password.into(),
        }
    }

    pub async fn read_from<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Self> {
        let ver = reader.read_u8().await?;
        if ver != USERPASS_AUTH_VERSION {
            return Err(ProtocolError::UnsupportedAuthVersion(ver));
        }
        let ulen = reader.read_u8().await? as usize;
        let mut ubuf = vec![0u8; ulen];
        reader.read_exact(&mut ubuf).await?;
        let plen = reader.read_u8().await? as usize;
        let mut pbuf = vec![0u8; plen];
        reader.read_exact(&mut pbuf).await?;
        Ok(Self {
            username: String::from_utf8(ubuf)?,
            password: String::from_utf8(pbuf)?,
        })
    }

    pub async fn write_to<W: AsyncWrite + Unpin>(&self, writer: &mut W) -> Result<()> {
        let ub = self.username.as_bytes();
        let pb = self.password.as_bytes();
        if ub.len() > 255 {
            return Err(ProtocolError::FieldTooLong(ub.len()));
        }
        if pb.len() > 255 {
            return Err(ProtocolError::FieldTooLong(pb.len()));
        }
        let mut buf = Vec::with_capacity(3 + ub.len() + pb.len());
        buf.push(USERPASS_AUTH_VERSION);
        buf.push(ub.len() as u8);
        buf.extend_from_slice(ub);
        buf.push(pb.len() as u8);
        buf.extend_from_slice(pb);
        writer.write_all(&buf).await?;
        Ok(())
    }
}

/// RFC 1929 Username/Password subnegotiation reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserPassReply {
    pub status: u8,
}

impl UserPassReply {
    pub fn succeeded() -> Self {
        Self {
            status: USERPASS_AUTH_SUCCESS,
        }
    }

    pub fn failed() -> Self {
        Self { status: 0x01 }
    }

    pub fn is_success(&self) -> bool {
        self.status == USERPASS_AUTH_SUCCESS
    }

    pub async fn read_from<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Self> {
        let mut buf = [0u8; 2];
        reader.read_exact(&mut buf).await?;
        if buf[0] != USERPASS_AUTH_VERSION {
            return Err(ProtocolError::UnsupportedAuthVersion(buf[0]));
        }
        Ok(Self { status: buf[1] })
    }

    pub async fn write_to<W: AsyncWrite + Unpin>(&self, writer: &mut W) -> Result<()> {
        writer
            .write_all(&[USERPASS_AUTH_VERSION, self.status])
            .await?;
        Ok(())
    }
}
