//! Durable grants are issued/revalidated/revoked only by the existing auth owner.
//! Middleware can save old data, but can neither create nor revive these grants.
use super::*;

pub(super) fn wall_now() -> Result<i64, Error> {
    i64::try_from(time::OffsetDateTime::now_utc().unix_timestamp_nanos())
        .map_err(|_| Error::Exhausted)
}

fn expiry(ttl: Duration) -> Result<i64, Error> {
    wall_now()?
        .checked_add(i64::try_from(ttl.as_nanos()).map_err(|_| Error::Exhausted)?)
        .ok_or(Error::Exhausted)
}

pub(super) async fn cleanup_grants(pool: &SqlitePool) -> Result<(), Error> {
    sqlx::query("DELETE FROM session_grants WHERE expires_at_ns <= ? OR NOT EXISTS (SELECT 1 FROM users WHERE users.id=session_grants.account_id AND users.credential_version=session_grants.credential_version)")
        .bind(wall_now()?).execute(pool).await?;
    Ok(())
}

pub(super) async fn admit_session(
    pool: &SqlitePool,
    registry: &mut Registry,
    verified: VerifiedAccount,
    activity: crate::login_policy::LoginActivity,
) -> Result<Option<User>, Error> {
    let version = verified.0.version;
    let Some(user) = registry.admit(verified, Instant::now())? else {
        return Ok(None);
    };
    // Metadata and an optional grant share one commit. On failure no admission
    // remains valid. Restored cookies never execute this path.
    let result: Result<(), Error> = async {
        let mut tx = pool.begin().await?;
        let updated = sqlx::query("UPDATE users SET last_login=?,last_login_ip=?,failed_login_attempts=?,lockout_seconds=? WHERE id=? AND credential_version=? AND enabled=1")
            .bind(lifecycle::now_seconds()).bind(activity.ip.to_string())
            .bind(activity.failures).bind(activity.lockout_seconds)
            .bind(user.account_id as i64).bind(version).execute(&mut *tx).await?;
        if updated.rows_affected() != 1 { return Err(Error::AccountChanged); }
        if registry.persistent {
            sqlx::query("INSERT INTO session_grants(token,account_id,credential_version,expires_at_ns) VALUES(?,?,?,?)")
                .bind(&user.auth_id).bind(user.account_id as i64).bind(version)
                .bind(expiry(registry.ttl)?).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }.await;
    if let Err(error) = result {
        registry.revoke(user.login_id);
        return Err(error);
    }
    Ok(Some(user))
}

pub(super) async fn restore_session(
    pool: &SqlitePool,
    registry: &mut Registry,
    token: &str,
) -> Result<Option<User>, Error> {
    // Normal invalid IDs are unauthenticated input, not storage/parse errors.
    if token.parse::<tower_sessions::session::Id>().is_err() {
        return Ok(None);
    }
    if !registry.persistent {
        let Some(id) = registry.bindings.get(token).copied() else {
            return Ok(None);
        };
        let user = registry.current_user(id, Instant::now());
        if user.is_none() {
            registry.session_principals.remove(&id);
        }
        return Ok(user);
    }
    if let Some(id) = registry.bindings.get(token).copied()
        && !registry.login_is_current(id, Instant::now())
    {
        revoke_session(pool, registry, id).await?;
        return Ok(None);
    }
    let row = sqlx::query("UPDATE session_grants SET expires_at_ns=? WHERE token=? AND expires_at_ns>? AND EXISTS (SELECT 1 FROM users WHERE users.id=session_grants.account_id AND users.enabled=1 AND users.credential_version=session_grants.credential_version) RETURNING account_id,credential_version")
        .bind(expiry(registry.ttl)?).bind(token)
        .bind(wall_now()?)
        .fetch_optional(pool).await?;
    let Some(row) = row else {
        if let Some(id) = registry.bindings.get(token) {
            registry.revoke(*id);
        }
        return Ok(None);
    };
    #[cfg(test)]
    after_commit(registry).await;
    let account_id: i64 = row.try_get("account_id")?;
    let version: i64 = row.try_get("credential_version")?;
    let Some(account) = registry
        .accounts
        .get(&(account_id as u64))
        .filter(|account| account.enabled && account.version == version)
    else {
        return Ok(None);
    };
    if let Some(id) = registry.bindings.get(token).copied() {
        let user = registry.current_user(id, Instant::now());
        // Storage I/O can cross the local inactivity boundary. Never leave a
        // renewed durable grant behind an expired/revoked process binding.
        if user.is_none() {
            revoke_session(pool, registry, id).await?;
        }
        return Ok(user);
    }
    // A new process creates a fresh Core event/binding, never reads persisted
    // indices or generations. The durable grant is unchanged by this binding.
    let Some(mut user) = registry.admit(VerifiedAccount(account.clone()), Instant::now())? else {
        return Ok(None);
    };
    registry.bindings.remove(&user.auth_id);
    user.auth_id = token.to_owned();
    registry
        .bindings
        .insert(user.auth_id.clone(), user.login_id);
    registry.tokens.insert(user.login_id, user.auth_id.clone());
    Ok(Some(user))
}

pub(super) async fn revoke_session(
    pool: &SqlitePool,
    registry: &mut Registry,
    id: usize,
) -> Result<(), Error> {
    if registry.persistent
        && let Some(token) = registry.tokens.get(&id)
    {
        sqlx::query("DELETE FROM session_grants WHERE token=?")
            .bind(token)
            .execute(pool)
            .await?;
    }
    // No await between commit and local revocation. The owner survives a
    // cancelled HTTP future; a process crash loses all local sockets/bindings.
    #[cfg(test)]
    after_commit(registry).await;
    registry.revoke(id);
    registry.session_principals.remove(&id);
    Ok(())
}

#[cfg(test)]
pub(super) async fn after_commit(registry: &mut Registry) {
    if let Some((reached, resume)) = registry.commit_gate.take() {
        let _ = reached.send(());
        let _ = resume.await;
    }
}

#[cfg(test)]
#[path = "durable_session_tests.rs"]
mod tests;
