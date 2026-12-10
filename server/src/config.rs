use std::{env, net::SocketAddr, path::PathBuf, time::Duration};

use crate::auth::Bootstrap;

pub struct Config {
    pub bind: SocketAddr,
    pub database_url: String,
    pub bootstrap_username: String,
    pub bootstrap_password_file: Option<PathBuf>,
    pub cookie_secure: bool,
    pub session_persistence: bool,
    pub session_ttl: Duration,
    pub max_message_size_mib: u32,
    pub allowed_origins: String,
    pub p2p: crate::p2p_network::Settings,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let ttl = value("CLIPCASCADE_SESSION_TTL_SECONDS", "31557600")?
            .parse::<u64>()
            .map_err(|_| "CLIPCASCADE_SESSION_TTL_SECONDS must be an integer")?;
        if ttl == 0 || ttl > 315_576_000 {
            return Err("CLIPCASCADE_SESSION_TTL_SECONDS must be in 1..=315576000".into());
        }
        let max_message_size_mib = value("CLIPCASCADE_MAX_MESSAGE_SIZE_MIB", "1")?
            .parse::<u32>()
            .map_err(|_| "CLIPCASCADE_MAX_MESSAGE_SIZE_MIB must be a positive integer")?;
        if max_message_size_mib == 0 {
            return Err("CLIPCASCADE_MAX_MESSAGE_SIZE_MIB must be positive".into());
        }
        Ok(Self {
            bind: value("CLIPCASCADE_BIND", "127.0.0.1:8080")?
                .parse()
                .map_err(|_| "CLIPCASCADE_BIND must be an IP address and port")?,
            database_url: value("CLIPCASCADE_DATABASE_URL", "sqlite://clipcascade.sqlite")?,
            bootstrap_username: value("CLIPCASCADE_BOOTSTRAP_USERNAME", "admin")?,
            bootstrap_password_file: env::var_os("CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE")
                .map(PathBuf::from),
            cookie_secure: value("CLIPCASCADE_COOKIE_SECURE", "false")?
                .parse()
                .map_err(|_| "CLIPCASCADE_COOKIE_SECURE must be true or false")?,
            session_persistence: value("CLIPCASCADE_SESSION_PERSISTENCE_ENABLED", "false")?
                .parse()
                .map_err(|_| "CLIPCASCADE_SESSION_PERSISTENCE_ENABLED must be true or false")?,
            session_ttl: Duration::from_secs(ttl),
            max_message_size_mib,
            allowed_origins: value("CLIPCASCADE_ALLOWED_ORIGINS", "*")?,
            p2p: crate::p2p_network::Settings::from_env()?,
        })
    }

    pub async fn bootstrap(&self) -> Result<Option<Bootstrap>, String> {
        let Some(path) = &self.bootstrap_password_file else {
            return Ok(None);
        };
        let metadata = tokio::fs::metadata(path)
            .await
            .map_err(|_| "Cannot read bootstrap password file metadata")?;
        if !metadata.is_file() || metadata.len() > 4096 {
            return Err(
                "Bootstrap password must be in a regular file of at most 4096 bytes".into(),
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(
                    "Bootstrap password file must not be accessible to group or others".into(),
                );
            }
        }
        let password = tokio::fs::read_to_string(path)
            .await
            .map_err(|_| "Cannot read bootstrap password file as UTF-8")?;
        // The file is the exact password, including whitespace; runners write no newline.
        if password.is_empty() {
            return Err("Bootstrap password file must not be empty".into());
        }
        Ok(Some(Bootstrap {
            username: self.bootstrap_username.clone(),
            password,
        }))
    }
}

pub(crate) fn value(key: &str, default: &str) -> Result<String, String> {
    match env::var(key) {
        Ok(value) => Ok(value),
        Err(env::VarError::NotPresent) => Ok(default.into()),
        Err(env::VarError::NotUnicode(_)) => Err(format!("{key} must be UTF-8")),
    }
}
