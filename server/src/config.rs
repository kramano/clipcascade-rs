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
    pub lifecycle: crate::auth::LifecycleSettings,
    pub lockout: clipcascade_rs::lockout::Config,
    pub trusted_proxies: crate::login_policy::TrustedProxies,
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
            lockout: lockout_config(value)?,
            lifecycle: crate::auth::LifecycleSettings::parse(
                value,
                time::OffsetDateTime::now_utc().unix_timestamp(),
            )?,
            trusted_proxies: crate::login_policy::TrustedProxies::parse(&value(
                "CLIPCASCADE_TRUSTED_PROXIES",
                "",
            )?)?,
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

fn lockout_config(
    mut read: impl FnMut(&str, &str) -> Result<String, String>,
) -> Result<clipcascade_rs::lockout::Config, String> {
    let mut config = crate::login_policy::defaults();
    let mut number = |key: &str, default: u64| -> Result<u64, String> {
        read(key, &default.to_string())?
            .parse::<u64>()
            .map_err(|_| format!("{key} must be a positive integer"))
    };
    config.max_users = usize::try_from(number(
        "CLIPCASCADE_LOCKOUT_MAX_USERS",
        config.max_users as u64,
    )?)
    .map_err(|_| "lockout user cap too large")?;
    config.max_ips = usize::try_from(number(
        "CLIPCASCADE_LOCKOUT_MAX_IPS",
        config.max_ips as u64,
    )?)
    .map_err(|_| "lockout IP cap too large")?;
    config.unique_ips = usize::try_from(number(
        "CLIPCASCADE_MAX_UNIQUE_IP_ATTEMPTS",
        config.unique_ips as u64,
    )?)
    .map_err(|_| "unique IP limit too large")?;
    config.attempts = number("CLIPCASCADE_MAX_ATTEMPTS_PER_IP", config.attempts)?;
    config.base_seconds = number("CLIPCASCADE_LOCK_TIMEOUT_SECONDS", config.base_seconds)?;
    config.scale = number("CLIPCASCADE_LOCK_TIMEOUT_SCALING_FACTOR", config.scale)?;
    config.retention_seconds = number(
        "CLIPCASCADE_LOCKOUT_RETENTION_SECONDS",
        config.retention_seconds,
    )?;
    if !crate::login_policy::valid_config(config) {
        return Err(
            "lockout settings must be positive, with max users <= 65536 and max IPs <= 262144"
                .into(),
        );
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lockout_configuration_is_validated_without_environment_races() {
        let keys = [
            "CLIPCASCADE_LOCKOUT_MAX_USERS",
            "CLIPCASCADE_LOCKOUT_MAX_IPS",
            "CLIPCASCADE_MAX_UNIQUE_IP_ATTEMPTS",
            "CLIPCASCADE_MAX_ATTEMPTS_PER_IP",
            "CLIPCASCADE_LOCK_TIMEOUT_SECONDS",
            "CLIPCASCADE_LOCK_TIMEOUT_SCALING_FACTOR",
            "CLIPCASCADE_LOCKOUT_RETENTION_SECONDS",
        ];
        for key in keys {
            for invalid in ["0", "-1", "1.5", "", "18446744073709551616"] {
                assert!(
                    lockout_config(|name, default| Ok(
                        if name == key { invalid } else { default }.into()
                    ))
                    .is_err(),
                    "{key}={invalid}"
                );
            }
        }
        for (key, invalid) in [(keys[0], "65537"), (keys[1], "262145")] {
            assert!(
                lockout_config(|name, default| Ok(
                    if name == key { invalid } else { default }.into()
                ))
                .is_err()
            );
        }
        let config = lockout_config(|_, default| Ok(default.into())).unwrap();
        assert_eq!(config, crate::login_policy::defaults());
        let large = lockout_config(|key, default| {
            Ok(if key == keys[4] {
                "18446744073709551615"
            } else {
                default
            }
            .into())
        })
        .unwrap();
        assert_eq!(large.base_seconds, u64::MAX);
    }
}
