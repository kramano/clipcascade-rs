//! Component schedules use mailbox acknowledgements, SQL locks and commit gates.
use super::*;
use tower_sessions::{
    SessionStore,
    session::{Id, Record},
};

const TTL: Duration = Duration::from_secs(3600);

async fn open(url: &str, persistent: bool) -> Backend {
    Backend::open_with_persistence(
        url,
        Some(Bootstrap {
            username: "admin".into(),
            password: "secret".into(),
        }),
        TTL,
        persistent,
    )
    .await
    .unwrap()
}

async fn login(backend: &Backend) -> User {
    backend
        .authenticate(Credentials {
            client_ip: "127.0.0.1".parse().unwrap(),
            username: "admin".into(),
            password: hex::encode(Sha3_512::digest(b"secret")),
        })
        .await
        .unwrap()
        .unwrap()
}

async fn restored(backend: &Backend, user: &User) -> Option<User> {
    AuthnBackend::get_user(backend, &user.auth_id)
        .await
        .unwrap()
}

fn record(user: &User) -> Record {
    Record {
        id: Id::default(),
        expiry_date: time::OffsetDateTime::now_utc() + time::Duration::hours(1),
        data: HashMap::from([
            (
                "axum-login.data".into(),
                serde_json::json!({"user_id":user.auth_id,"auth_hash":user.password_hash.as_bytes()}),
            ),
            ("clipcascade.authenticated".into(), serde_json::json!(true)),
        ]),
    }
}

#[tokio::test]
async fn stale_save_after_revoke_cannot_reauthorize_across_restart() {
    for scope in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("db").display());
        let backend = open(&url, true).await;
        let user = login(&backend).await;
        let mut old = record(&user);
        backend.sessions.create(&mut old).await.unwrap();
        match scope {
            0 => backend.revoke_login(user.login_id).await.unwrap(),
            1 => {
                backend
                    .logout_sessions(user.login_id, LogoutScope::CurrentUser)
                    .await
                    .unwrap();
            }
            _ => {
                backend
                    .logout_sessions(user.login_id, LogoutScope::All)
                    .await
                    .unwrap();
            }
        }
        // This is precisely SessionManager's post-response late save, including
        // the library's upsert behavior after deletion of the HTTP record.
        backend.sessions.delete(&old.id).await.unwrap();
        backend.sessions.save(&old).await.unwrap();
        assert!(backend.sessions.load(&old.id).await.unwrap().is_some());
        assert!(restored(&backend, &user).await.is_none());
        backend.shutdown().await.unwrap();
        let backend = open(&url, true).await;
        assert!(backend.sessions.load(&old.id).await.unwrap().is_some());
        assert!(restored(&backend, &user).await.is_none());
        backend.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn verified_credentials_cannot_cross_user_or_global_logout() {
    for scope in [LogoutScope::CurrentUser, LogoutScope::All] {
        let backend = open("sqlite::memory:", true).await;
        let user = login(&backend).await;
        let verified = backend
            .verify_credentials(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: "admin".into(),
                password: hex::encode(Sha3_512::digest(b"secret")),
            })
            .await
            .unwrap()
            .unwrap();
        backend.logout_sessions(user.login_id, scope).await.unwrap();
        assert!(backend.admit(verified).await.unwrap().is_none());
        assert!(restored(&backend, &user).await.is_none());
        assert!(login(&backend).await.login_id > user.login_id);
        backend.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn committed_revocation_survives_crash_before_registry_update_or_reply() {
    for operation in 0..7 {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("db").display());
        let backend = open(&url, true).await;
        let admin = login(&backend).await;
        backend
            .create_user(
                admin.login_id,
                "alice".into(),
                "wire".into(),
                "USER".into(),
                true,
            )
            .await
            .unwrap();
        let alice = backend
            .authenticate(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: "alice".into(),
                password: "wire".into(),
            })
            .await
            .unwrap()
            .unwrap();
        let (reached, committed) = oneshot::channel();
        let (resume, blocked) = oneshot::channel();
        backend
            .request(|reply| Command::CommitGate(reached, blocked, reply))
            .await
            .unwrap();
        let worker = backend.clone();
        let id = alice.login_id;
        let task = tokio::spawn(async move {
            match operation {
                0 => {
                    worker.revoke_login(id).await?;
                }
                1 => {
                    worker.logout_sessions(id, LogoutScope::CurrentUser).await?;
                }
                2 => {
                    worker
                        .logout_sessions(admin.login_id, LogoutScope::All)
                        .await?;
                }
                3 => {
                    worker.change_password(id, None, "new".into()).await?;
                }
                4 => {
                    worker
                        .change_account(
                            admin.login_id,
                            "alice".into(),
                            AccountChange::Rename("renamed".into()),
                        )
                        .await?;
                }
                5 => {
                    worker
                        .change_account(
                            admin.login_id,
                            "alice".into(),
                            AccountChange::Enabled(false),
                        )
                        .await?;
                }
                _ => {
                    worker.delete_user(admin.login_id, "alice".into()).await?;
                }
            }
            Ok::<_, Error>(())
        });
        tokio::time::timeout(Duration::from_secs(10), committed)
            .await
            .unwrap()
            .unwrap();
        // SQL has committed, but the registry is explicitly blocked before the
        // first local revocation. Aborting the owner models loss of all RAM.
        backend.owner_abort.abort();
        assert!(matches!(task.await.unwrap(), Err(Error::Closed)));
        drop(resume);
        drop(backend);
        let reopened = open(&url, true).await;
        assert!(
            restored(&reopened, &alice).await.is_none(),
            "operation {operation}"
        );
        reopened.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn cancelled_logout_commits_before_fifo_barrier_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = open(&url, true).await;
    let user = login(&backend).await;
    let pool = SqlitePool::connect(&url).await.unwrap();
    let mut lock = pool.begin().await.unwrap();
    sqlx::query("UPDATE users SET username=username")
        .execute(&mut *lock)
        .await
        .unwrap();
    let (reply, cancelled) = oneshot::channel();
    backend
        .tx
        .send(Command::Logout(
            user.login_id,
            LogoutScope::CurrentUser,
            reply,
        ))
        .await
        .unwrap();
    drop(cancelled);
    lock.commit().await.unwrap();
    // The next command cannot pass the mutation in the bounded FIFO owner.
    assert!(restored(&backend, &user).await.is_none());
    backend.shutdown().await.unwrap();
    let backend = open(&url, true).await;
    assert!(restored(&backend, &user).await.is_none());
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn database_failure_does_not_acknowledge_revocation_or_authorize_restore() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = open(&url, true).await;
    let user = login(&backend).await;
    let pool = SqlitePool::connect(&url).await.unwrap();
    sqlx::query("CREATE TRIGGER reject_revoke BEFORE DELETE ON session_grants BEGIN SELECT RAISE(ABORT,'blocked'); END").execute(&pool).await.unwrap();
    assert!(backend.revoke_login(user.login_id).await.is_err());
    assert!(restored(&backend, &user).await.is_some());
    sqlx::query("CREATE TRIGGER reject_restore BEFORE UPDATE ON session_grants BEGIN SELECT RAISE(ABORT,'blocked'); END").execute(&pool).await.unwrap();
    assert!(
        AuthnBackend::get_user(&backend, &user.auth_id)
            .await
            .is_err()
    );
    assert!(
        AuthnBackend::get_user(&backend, &"not-an-id".into())
            .await
            .unwrap()
            .is_none()
    );
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn expired_missing_corrupt_records_and_grants_fail_closed_and_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = open(&url, true).await;
    let user = login(&backend).await;
    let pool = SqlitePool::connect(&url).await.unwrap();
    let mut row = record(&user);
    backend.sessions.create(&mut row).await.unwrap();
    sqlx::query("UPDATE tower_sessions SET data=x'00'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(backend.sessions.load(&row.id).await.unwrap().is_none());
    assert!(
        backend
            .sessions
            .load(&Id::default())
            .await
            .unwrap()
            .is_none()
    );
    row.data
        .insert("axum-login.data".into(), serde_json::json!({"user_id":0}));
    backend.sessions.save(&row).await.unwrap();
    assert!(backend.sessions.load(&row.id).await.unwrap().is_none());
    row.expiry_date = time::OffsetDateTime::now_utc() - time::Duration::seconds(10);
    backend.sessions.save(&row).await.unwrap();
    assert!(backend.sessions.load(&row.id).await.unwrap().is_none());
    backend.sessions.cleanup().await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM tower_sessions")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    sqlx::query("UPDATE session_grants SET expires_at_ns=0")
        .execute(&pool)
        .await
        .unwrap();
    assert!(restored(&backend, &user).await.is_none());
    backend.shutdown().await.unwrap();
    let backend = open(&url, true).await;
    assert!(restored(&backend, &user).await.is_none());
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn migration_preserves_old_checksum_accounts_and_bootstrap() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let pool = SqlitePool::connect_with(
        SqliteConnectOptions::from_str(&url)
            .unwrap()
            .create_if_missing(true),
    )
    .await
    .unwrap();
    let all = sqlx::migrate!("./migrations");
    let old = sqlx::migrate::Migrator {
        migrations: std::borrow::Cow::Owned(vec![all.iter().next().unwrap().clone()]),
        ..all
    };
    old.run(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO users(username,password_hash,role,enabled) VALUES('existing',?,'ADMIN',1)",
    )
    .bind(hash_password("wire").unwrap())
    .execute(&pool)
    .await
    .unwrap();
    let checksum: Vec<u8> =
        sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version=1")
            .fetch_one(&pool)
            .await
            .unwrap();
    let backend = open(&url, true).await;
    assert_eq!(
        checksum,
        sqlx::query_scalar::<_, Vec<u8>>("SELECT checksum FROM _sqlx_migrations WHERE version=1")
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    assert!(
        backend
            .authenticate(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: "existing".into(),
                password: "wire".into()
            })
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        backend
            .authenticate(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: "admin".into(),
                password: "wire".into()
            })
            .await
            .unwrap()
            .is_none()
    );
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn sql_library_envelope_preserves_exact_json_and_auth_hash_bytes() {
    let backend = open("sqlite::memory:", true).await;
    let user = login(&backend).await;
    let mut row = record(&user);
    row.data.insert(
        "numbers".into(),
        serde_json::from_str("[0,255,18446744073709551616,0.12345678901234567890123456789]")
            .unwrap(),
    );
    backend.sessions.create(&mut row).await.unwrap();
    let loaded = backend.sessions.load(&row.id).await.unwrap().unwrap();
    assert_eq!(loaded.data, row.data);
    assert_eq!(loaded.id, row.id);
    assert_eq!(loaded.expiry_date, row.expiry_date);
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn recovery_uses_stable_account_not_reused_core_index() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = open(&url, true).await;
    let admin = login(&backend).await;
    backend
        .create_user(
            admin.login_id,
            "alice".into(),
            "wire".into(),
            "USER".into(),
            true,
        )
        .await
        .unwrap();
    let alice = backend
        .authenticate(Credentials {
            client_ip: "127.0.0.1".parse().unwrap(),
            username: "alice".into(),
            password: "wire".into(),
        })
        .await
        .unwrap()
        .unwrap();
    backend.shutdown().await.unwrap();
    let backend = open(&url, true).await;
    // Occupy the former Alice index with a new administrator login first.
    login(&backend).await;
    assert_eq!(login(&backend).await.login_id, alice.login_id);
    let recovered = restored(&backend, &alice).await.unwrap();
    assert_eq!(recovered.account_id, alice.account_id);
    assert_eq!(recovered.username, "alice");
    assert_ne!(recovered.login_id, alice.login_id);
    assert_eq!(
        restored(&backend, &alice).await.unwrap().login_id,
        recovered.login_id
    );
    let socket = backend
        .open_socket(recovered.login_id)
        .await
        .unwrap()
        .unwrap();
    let (handle, _, closed) = socket.into_parts();
    backend.revoke_login(recovered.login_id).await.unwrap();
    assert!(*closed.borrow());
    assert!(!backend.connect_socket(&handle, false, None).await.unwrap());
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn memory_tokens_do_not_authorize_reused_indices_in_new_process() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = open(&url, false).await;
    let old = login(&backend).await;
    backend.shutdown().await.unwrap();
    let backend = open(&url, false).await;
    assert_eq!(login(&backend).await.login_id, old.login_id);
    assert!(restored(&backend, &old).await.is_none());
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn global_logout_rolls_back_versions_if_http_record_deletion_fails() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = open(&url, true).await;
    let user = login(&backend).await;
    let mut old = record(&user);
    backend.sessions.create(&mut old).await.unwrap();
    let pool = SqlitePool::connect(&url).await.unwrap();
    sqlx::query("CREATE TRIGGER reject_global BEFORE DELETE ON tower_sessions BEGIN SELECT RAISE(ABORT,'test failure'); END")
        .execute(&pool).await.unwrap();
    assert!(
        backend
            .logout_sessions(user.login_id, LogoutScope::All)
            .await
            .is_err()
    );
    assert!(restored(&backend, &user).await.is_some());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT credential_version FROM users WHERE id=?")
            .bind(user.account_id as i64)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[test]
fn inactivity_deadlines_preserve_subsecond_precision() {
    let ttl = Duration::from_millis(250);
    let before = wall_now().unwrap();
    let deadline = expiry(ttl).unwrap();
    let after = wall_now().unwrap();
    assert!(deadline >= before + 250_000_000);
    assert!(deadline <= after + 250_000_000);
}

#[tokio::test]
async fn expired_local_binding_cannot_renew_a_grant_then_revive_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = open(&url, true).await;
    let user = login(&backend).await;
    // Advance only the monotonic Core clock: the persisted wall-clock grant
    // remains unexpired. This also models the boundary crossed during SQL I/O.
    tokio::time::pause();
    tokio::time::advance(TTL + Duration::from_secs(1)).await;
    // Keep the advanced instant, but resume before awaiting the real SQLite
    // worker: an idle paused runtime can auto-advance SQLx's pool timeout.
    tokio::time::resume();
    assert!(restored(&backend, &user).await.is_none());
    backend.shutdown().await.unwrap();
    let backend = open(&url, true).await;
    assert!(restored(&backend, &user).await.is_none());
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn expiry_between_sql_renewal_and_local_admission_deletes_the_renewed_grant() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = open(&url, true).await;
    let user = login(&backend).await;
    let (reached, renewed) = oneshot::channel();
    let (resume, blocked) = oneshot::channel();
    backend
        .request(|reply| Command::CommitGate(reached, blocked, reply))
        .await
        .unwrap();
    let worker = backend.clone();
    let token = user.auth_id.clone();
    let restore = tokio::spawn(async move { AuthnBackend::get_user(&worker, &token).await });
    renewed.await.unwrap();
    tokio::time::pause();
    tokio::time::advance(TTL + Duration::from_secs(1)).await;
    // Preserve the controlled expiry-after-renewal schedule without letting
    // virtual time race the subsequent real SQLite grant deletion.
    tokio::time::resume();
    resume.send(()).unwrap();
    assert!(restore.await.unwrap().unwrap().is_none());
    backend.shutdown().await.unwrap();
    let backend = open(&url, true).await;
    assert!(restored(&backend, &user).await.is_none());
    backend.shutdown().await.unwrap();
}
