use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub enum AuthConfig {
    #[default]
    None,
    UsernamePassword {
        username: String,
        password: String,
    },
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub auth: AuthConfig,
    pub timeout: Option<Duration>,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            auth: AuthConfig::None,
            timeout: Some(Duration::from_secs(30)),
        }
    }
}

impl ClientConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_password(
        mut self,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        self.auth = AuthConfig::UsernamePassword {
            username: username.into(),
            password: password.into(),
        };
        self
    }

    pub fn with_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }
}
