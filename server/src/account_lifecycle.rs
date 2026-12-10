//! SQLite lifecycle operations. All calls precede serving or run in the auth owner.
use super::*;
use clipcascade_rs::account_policy::{can_create, should_purge};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub maximum: Option<u64>,
    pub purge_before: Option<i64>,
}

impl Settings {
    pub fn parse(
        mut read: impl FnMut(&str, &str) -> Result<String, String>,
        now: i64,
    ) -> Result<Self, String> {
        let cap = read("CLIPCASCADE_MAX_USER_ACCOUNTS", "-1")?
            .parse::<i64>()
            .map_err(|_| "CLIPCASCADE_MAX_USER_ACCOUNTS must be -1 or a nonnegative integer")?;
        if cap < -1 {
            return Err("CLIPCASCADE_MAX_USER_ACCOUNTS must be >= -1".into());
        }
        let timeout = read("CLIPCASCADE_ACCOUNT_PURGE_TIMEOUT_SECONDS", "-1")?
            .parse::<i64>()
            .map_err(|_| "CLIPCASCADE_ACCOUNT_PURGE_TIMEOUT_SECONDS must be an integer")?;
        let cutoff = read("CLIPCASCADE_ACCOUNT_PURGE_BEFORE_SECONDS", "")?;
        let purge_before = if cutoff.is_empty() {
            if timeout < 0 {
                None
            } else {
                Some(now.saturating_sub(timeout))
            }
        } else {
            let cutoff = cutoff
                .parse::<i64>()
                .map_err(|_| "purge cutoff must be nonnegative epoch seconds")?;
            if cutoff < 0 || timeout >= 0 {
                return Err(
                    "purge cutoff must be nonnegative and cannot accompany an enabled timeout"
                        .into(),
                );
            }
            Some(cutoff)
        };
        Ok(Self {
            maximum: (cap >= 0).then_some(cap as u64),
            purge_before,
        })
    }
}

pub(super) struct NewAccount {
    pub username: String,
    pub password_hash: String,
    pub role: Role,
    pub enabled: bool,
    pub ip: Option<std::net::IpAddr>,
}

pub(super) fn now_seconds() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// The count and insert share a transaction and the single writer owner. There
/// is no cached quota to consume on rollback. Future signup must call this path.
pub(super) async fn insert(
    pool: &SqlitePool,
    settings: Settings,
    new: &NewAccount,
) -> Result<Option<u64>, Error> {
    let mut tx = pool.begin().await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role='USER'")
        .fetch_one(&mut *tx)
        .await?;
    if !can_create(new.role == Role::Admin, count as u64, settings.maximum) {
        return Ok(None);
    }
    let row = sqlx::query("INSERT INTO users(username,password_hash,role,enabled,first_signup,first_signup_ip,failed_login_attempts) VALUES(?,?,?,?,?,?,0)")
        .bind(&new.username).bind(&new.password_hash).bind(new.role.as_str()).bind(new.enabled)
        .bind(now_seconds()).bind(new.ip.map(|ip| ip.to_string()))
        .execute(&mut *tx).await?;
    let id = u64::try_from(row.last_insert_rowid()).map_err(|_| Error::Exhausted)?;
    tx.commit().await?;
    Ok(Some(id))
}

pub(super) async fn purge(pool: &SqlitePool, cutoff: Option<i64>) -> Result<(), Error> {
    let Some(cutoff) = cutoff else {
        return Ok(());
    };
    let mut tx = pool.begin().await?;
    for row in sqlx::query("SELECT id,role,first_signup,last_login FROM users")
        .fetch_all(&mut *tx)
        .await?
    {
        if should_purge(
            row.try_get::<String, _>("role")? == "ADMIN",
            row.try_get("first_signup")?,
            row.try_get("last_login")?,
            cutoff,
        ) {
            sqlx::query("DELETE FROM users WHERE id=?")
                .bind(row.try_get::<i64, _>("id")?)
                .execute(&mut *tx)
                .await?;
        }
    }
    // foreign_keys is explicitly enabled on every owner connection: account
    // deletion cascades grants. Stale middleware records have no authorization.
    tx.commit().await?;
    Ok(())
}
