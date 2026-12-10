// Included in auth::tests; store evidence is separate from HTTP-only contracts.
async fn lifecycle_open(url: &str, maximum: Option<u64>, cutoff: Option<i64>) -> Backend {
    Backend::open_with_lifecycle(
        url,
        Some(Bootstrap {
            username: "admin".into(),
            password: "bootstrap secret".into(),
        }),
        TTL,
        true,
        crate::login_policy::defaults(),
        LifecycleSettings {
            maximum,
            purge_before: cutoff,
        },
    )
    .await
    .unwrap()
}

async fn activity(
    pool: &SqlitePool,
    name: &str,
) -> (
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
) {
    sqlx::query_as("SELECT first_signup,first_signup_ip,last_login,last_login_ip,password_changed_at,failed_login_attempts,lockout_seconds FROM users WHERE username=?")
        .bind(name).fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn lifecycle_metadata_tracks_only_committed_credential_events() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let before = lifecycle::now_seconds();
    let backend = lifecycle_open(&url, None, None).await;
    let pool = SqlitePool::connect(&url).await.unwrap();
    let boot = activity(&pool, "admin").await;
    assert!(boot.0.unwrap() >= before);
    assert_eq!(
        (boot.1, boot.2, boot.3, boot.4, boot.5, boot.6),
        (None, None, None, None, Some(0), None)
    );
    let admin = login(&backend, "admin", "bootstrap secret").await;
    let ip = "192.0.2.8".parse().unwrap();
    assert_eq!(
        backend
            .create_user_from(
                admin.login_id,
                Registration {
                    username: "alice".into(),
                    password: digest("old"),
                    role: "USER".into(),
                    enabled: true
                },
                Some(ip)
            )
            .await
            .unwrap(),
        Mutation::Applied
    );
    let created = activity(&pool, "alice").await;
    assert!(created.0.unwrap() >= before && created.0.unwrap() <= lifecycle::now_seconds());
    assert_eq!(created.1.as_deref(), Some("192.0.2.8"));
    assert_eq!(
        (created.2, created.3, created.4, created.5, created.6),
        (None, None, None, Some(0), None)
    );
    assert!(
        backend
            .authenticate(credentials("alice", "wrong"))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(activity(&pool, "alice").await.2, None);
    let delayed = backend
        .verify_credentials(credentials("alice", "old"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(activity(&pool, "alice").await.2, None);
    let alice = backend.admit(delayed).await.unwrap().unwrap();
    let logged = activity(&pool, "alice").await;
    assert!(logged.2.unwrap() >= before && logged.2.unwrap() <= lifecycle::now_seconds());
    assert_eq!(logged.3.as_deref(), Some("127.0.0.1"));
    assert_eq!((logged.5, logged.6), (Some(1), Some(0)));
    // Use historical sentinel seconds to prove cookie restoration does not write.
    sqlx::query("UPDATE users SET last_login=123 WHERE username='alice'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        AuthnBackend::get_user(&backend, &alice.id())
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(activity(&pool, "alice").await.2, Some(123));
    let delayed = backend
        .verify_credentials(credentials("alice", "old"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        backend
            .change_password(admin.login_id, Some("alice".into()), digest("new"))
            .await
            .unwrap(),
        Mutation::Applied
    );
    assert!(backend.admit(delayed).await.unwrap().is_none());
    let changed = activity(&pool, "alice").await;
    assert_eq!(changed.2, Some(123));
    assert!(changed.4.unwrap() >= before);
    assert_eq!(
        backend
            .change_account(
                admin.login_id,
                "alice".into(),
                AccountChange::Rename("renamed".into())
            )
            .await
            .unwrap(),
        Mutation::Applied
    );
    assert_eq!(
        backend
            .change_account(
                admin.login_id,
                "renamed".into(),
                AccountChange::Enabled(false)
            )
            .await
            .unwrap(),
        Mutation::Applied
    );
    assert_eq!(activity(&pool, "renamed").await, changed);
    backend.shutdown().await.unwrap();
    let backend = lifecycle_open(&url, None, None).await;
    assert_eq!(activity(&pool, "renamed").await, changed);
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn lifecycle_last_quota_concurrent_creation_failure_and_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = lifecycle_open(&url, Some(1), None).await;
    let admin = login(&backend, "admin", "bootstrap secret").await;
    let pool = SqlitePool::connect(&url).await.unwrap();
    sqlx::query("CREATE TRIGGER fail_create AFTER INSERT ON users BEGIN SELECT RAISE(ABORT,'injected'); END").execute(&pool).await.unwrap();
    assert!(
        backend
            .create_user(
                admin.login_id,
                "failed".into(),
                digest("old"),
                "USER".into(),
                false
            )
            .await
            .is_err()
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users WHERE role='USER'")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    sqlx::query("DROP TRIGGER fail_create")
        .execute(&pool)
        .await
        .unwrap();
    let mut tasks = tokio::task::JoinSet::new();
    for i in 0..8 {
        let b = backend.clone();
        let actor = admin.login_id;
        tasks.spawn(async move {
            b.create_user(
                actor,
                format!("racer{i}"),
                digest("old"),
                "USER".into(),
                i % 2 == 0,
            )
            .await
            .unwrap()
        });
    }
    let mut applied = 0;
    while let Some(result) = tasks.join_next().await {
        match result.unwrap() {
            Mutation::Applied => applied += 1,
            other => assert_eq!(other, Mutation::Invalid),
        }
    }
    assert_eq!(applied, 1);
    let winner: String = sqlx::query_scalar("SELECT username FROM users WHERE role='USER'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        backend.delete_user(admin.login_id, winner).await.unwrap(),
        Mutation::Applied
    );
    let hash = backend.password_hash(digest("old")).await.unwrap();
    // Control the actual owner boundary without introducing a competing SQLite
    // writer: deferred transaction upgrades may correctly fail SQLITE_BUSY.
    let (reached, committed) = oneshot::channel();
    let (resume, blocked) = oneshot::channel();
    backend
        .request(|reply| Command::CommitGate(reached, blocked, reply))
        .await
        .unwrap();
    let (reply, cancelled) = oneshot::channel();
    backend
        .tx
        .send(Command::Create {
            actor: admin.login_id,
            new: NewAccount {
                username: "cancelled".into(),
                password_hash: hash,
                role: Role::User,
                enabled: false,
                ip: None,
            },
            reply,
        })
        .await
        .unwrap();
    // Drop the waiter as soon as the mailbox accepts the command, before
    // waiting for its commit; the owner must still reach the commit barrier.
    drop(cancelled);
    tokio::time::timeout(Duration::from_secs(30), committed)
        .await
        .expect("accepted creation must finish despite a cancelled waiter")
        .unwrap();
    resume.send(()).unwrap();
    // FIFO acknowledgement observes registry completion after waiter cancellation.
    assert!(
        backend
            .request(|reply| Command::Snapshot("cancelled".into(), reply))
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        backend
            .create_user(
                admin.login_id,
                "overflow".into(),
                digest("old"),
                "USER".into(),
                true
            )
            .await
            .unwrap(),
        Mutation::Invalid
    );
    backend.shutdown().await.unwrap();
    let backend = lifecycle_open(&url, Some(0), None).await;
    let admin = login(&backend, "admin", "bootstrap secret").await;
    assert_eq!(
        backend
            .create_user(
                admin.login_id,
                "zero".into(),
                digest("old"),
                "USER".into(),
                true
            )
            .await
            .unwrap(),
        Mutation::Invalid
    );
    assert!(
        backend
            .request(|reply| Command::Snapshot("cancelled".into(), reply))
            .await
            .unwrap()
            .is_some()
    );
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn lifecycle_purge_cutoff_nulls_admin_disabled_atomicity_and_grants() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = lifecycle_open(&url, None, None).await;
    let admin = login(&backend, "admin", "bootstrap secret").await;
    let pool = SqlitePool::connect(&url).await.unwrap();
    for name in [
        "old", "disabled", "equal", "recent", "null", "zero", "negative",
    ] {
        assert_eq!(
            backend
                .create_user(
                    admin.login_id,
                    name.into(),
                    digest("old"),
                    "USER".into(),
                    name != "disabled"
                )
                .await
                .unwrap(),
            Mutation::Applied
        );
    }
    let old = login(&backend, "old", "old").await;
    let token = old.id();
    backend.shutdown().await.unwrap();
    sqlx::query("UPDATE users SET first_signup=10,last_login=NULL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET last_login=100 WHERE username='equal'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET last_login=101 WHERE username='recent'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET first_signup=NULL WHERE username='null'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET first_signup=0,last_login=0 WHERE username='zero'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET first_signup=-1,last_login=-1 WHERE username='negative'")
        .execute(&pool)
        .await
        .unwrap();
    let backend = lifecycle_open(&url, None, None).await;
    assert!(
        AuthnBackend::get_user(&backend, &token)
            .await
            .unwrap()
            .is_some()
    );
    backend.shutdown().await.unwrap();
    // Eight rows initially: fail only AFTER the second deletion, proving the
    // first deletion and its grant cascade also roll back, regardless of order.
    sqlx::query("CREATE TRIGGER fail_purge AFTER DELETE ON users WHEN (SELECT COUNT(*) FROM users)=6 BEGIN SELECT RAISE(ABORT,'injected'); END").execute(&pool).await.unwrap();
    let failed = Backend::open_with_lifecycle(
        &url,
        None,
        TTL,
        true,
        crate::login_policy::defaults(),
        LifecycleSettings {
            maximum: None,
            purge_before: Some(100),
        },
    )
    .await;
    assert!(matches!(failed, Err(Error::Storage(_))));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users")
            .fetch_one(&pool)
            .await
            .unwrap(),
        8
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM session_grants WHERE token=?")
            .bind(&token)
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    sqlx::query("DROP TRIGGER fail_purge")
        .execute(&pool)
        .await
        .unwrap();
    let backend = lifecycle_open(&url, None, Some(100)).await;
    for name in ["admin", "equal", "recent", "null", "zero", "negative"] {
        assert!(
            backend
                .request(|reply| Command::Snapshot(name.into(), reply))
                .await
                .unwrap()
                .is_some(),
            "{name}"
        );
    }
    for name in ["old", "disabled"] {
        assert!(
            backend
                .request(|reply| Command::Snapshot(name.into(), reply))
                .await
                .unwrap()
                .is_none()
        );
    }
    assert!(
        AuthnBackend::get_user(&backend, &token)
            .await
            .unwrap()
            .is_none()
    );
    let admin = login(&backend, "admin", "bootstrap secret").await;
    assert_eq!(
        backend
            .create_user(
                admin.login_id,
                "old".into(),
                digest("new"),
                "USER".into(),
                true
            )
            .await
            .unwrap(),
        Mutation::Applied
    );
    assert_ne!(
        login(&backend, "old", "new").await.account_id,
        old.account_id
    );
    assert!(
        AuthnBackend::get_user(&backend, &token)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM session_grants WHERE token=?")
            .bind(&token)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    backend.shutdown().await.unwrap();
    let backend = lifecycle_open(&url, None, None).await;
    assert!(
        AuthnBackend::get_user(&backend, &token)
            .await
            .unwrap()
            .is_none()
    );
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn lifecycle_admission_rolls_back_metadata_when_grant_insert_fails() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("db").display());
    let backend = lifecycle_open(&url, None, None).await;
    let pool = SqlitePool::connect(&url).await.unwrap();
    let original = activity(&pool, "admin").await;
    sqlx::query("CREATE TRIGGER fail_grant BEFORE INSERT ON session_grants BEGIN SELECT RAISE(ABORT,'injected'); END").execute(&pool).await.unwrap();
    assert!(
        backend
            .authenticate(credentials("admin", "bootstrap secret"))
            .await
            .is_err()
    );
    assert_eq!(activity(&pool, "admin").await, original);
    assert!(backend.get_user(&0).await.unwrap().is_none());
    sqlx::query("DROP TRIGGER fail_grant")
        .execute(&pool)
        .await
        .unwrap();
    let admin = login(&backend, "admin", "bootstrap secret").await;
    let original = activity(&pool, "admin").await;
    sqlx::query("CREATE TRIGGER fail_password AFTER UPDATE OF password_hash ON users BEGIN SELECT RAISE(ABORT,'injected'); END").execute(&pool).await.unwrap();
    assert!(
        backend
            .change_password(admin.login_id, None, digest("new"))
            .await
            .is_err()
    );
    assert_eq!(activity(&pool, "admin").await, original);
    assert!(backend.get_user(&admin.login_id).await.unwrap().is_some());
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[test]
fn lifecycle_settings_boundaries_are_explicit() {
    let parse = |key: &str, value: &str| {
        LifecycleSettings::parse(
            |k, default| Ok(if k == key { value } else { default }.into()),
            100,
        )
    };
    assert_eq!(parse("", "").unwrap(), LifecycleSettings::default());
    for invalid in ["-2", "x", "", "9223372036854775808"] {
        assert!(parse("CLIPCASCADE_MAX_USER_ACCOUNTS", invalid).is_err());
    }
    assert_eq!(
        parse("CLIPCASCADE_MAX_USER_ACCOUNTS", "0").unwrap().maximum,
        Some(0)
    );
    assert_eq!(
        parse("CLIPCASCADE_ACCOUNT_PURGE_TIMEOUT_SECONDS", "-2")
            .unwrap()
            .purge_before,
        None
    );
    assert_eq!(
        parse("CLIPCASCADE_ACCOUNT_PURGE_TIMEOUT_SECONDS", "0")
            .unwrap()
            .purge_before,
        Some(100)
    );
    assert_eq!(
        parse("CLIPCASCADE_ACCOUNT_PURGE_TIMEOUT_SECONDS", "101")
            .unwrap()
            .purge_before,
        Some(-1)
    );
    assert_eq!(
        parse("CLIPCASCADE_ACCOUNT_PURGE_BEFORE_SECONDS", "0")
            .unwrap()
            .purge_before,
        Some(0)
    );
    assert!(parse("CLIPCASCADE_ACCOUNT_PURGE_BEFORE_SECONDS", "-1").is_err());
    assert!(
        LifecycleSettings::parse(
            |key, default| Ok(match key {
                "CLIPCASCADE_ACCOUNT_PURGE_BEFORE_SECONDS" => "100",
                "CLIPCASCADE_ACCOUNT_PURGE_TIMEOUT_SECONDS" => "0",
                _ => default,
            }
            .into()),
            100
        )
        .is_err()
    );
}

#[tokio::test]
async fn lifecycle_migrates_existing_database_without_inventing_activity_or_purging_unknown_age() {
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
        migrations: std::borrow::Cow::Owned(all.iter().take(2).cloned().collect()),
        ..all
    };
    old.run(&pool).await.unwrap();
    let hash = hash_password(&digest("old")).unwrap();
    for (name, role) in [("admin", "ADMIN"), ("legacy", "USER")] {
        sqlx::query("INSERT INTO users(username,password_hash,role,enabled) VALUES(?,?,?,1)")
            .bind(name)
            .bind(&hash)
            .bind(role)
            .execute(&pool)
            .await
            .unwrap();
    }
    let checksums: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&pool)
            .await
            .unwrap();
    let backend = lifecycle_open(&url, Some(0), Some(i64::MAX)).await;
    assert_eq!(
        sqlx::query_scalar::<_, Vec<u8>>(
            "SELECT checksum FROM _sqlx_migrations WHERE version<3 ORDER BY version"
        )
        .fetch_all(&pool)
        .await
        .unwrap(),
        checksums
    );
    for name in ["admin", "legacy"] {
        assert_eq!(
            activity(&pool, name).await,
            (None, None, None, None, None, None, None)
        );
    }
    let user = login(&backend, "legacy", "old").await;
    let metadata = activity(&pool, "legacy").await;
    assert_eq!(metadata.0, None);
    assert_eq!(metadata.1, None);
    assert!(metadata.2.is_some());
    assert_eq!((metadata.5, metadata.6), (Some(0), Some(0)));
    assert_eq!(
        backend
            .change_password(user.login_id, None, digest("new"))
            .await
            .unwrap(),
        Mutation::Applied
    );
    assert!(activity(&pool, "legacy").await.4.is_some());
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn lifecycle_name_reuse_rejects_verified_callbacks_and_keeps_lockout() {
    for rename in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("db").display());
        let backend = lifecycle_open(&url, None, None).await;
        let (admin, original) = create_alice(&backend).await;
        let delayed = backend
            .verify_credentials(credentials("alice", "old"))
            .await
            .unwrap()
            .unwrap();
        if rename {
            assert_eq!(
                backend
                    .change_account(
                        admin.login_id,
                        "alice".into(),
                        AccountChange::Rename("renamed".into())
                    )
                    .await
                    .unwrap(),
                Mutation::Applied
            );
        } else {
            assert_eq!(
                backend
                    .delete_user(admin.login_id, "alice".into())
                    .await
                    .unwrap(),
                Mutation::Applied
            );
        }
        // Lock the now-unoccupied name; recreating it must not clear the policy.
        for _ in 0..crate::login_policy::defaults().attempts {
            assert!(
                backend
                    .authenticate(credentials("alice", "wrong"))
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(
            backend
                .create_user(
                    admin.login_id,
                    "alice".into(),
                    digest("new"),
                    "USER".into(),
                    true
                )
                .await
                .unwrap(),
            Mutation::Applied
        );
        assert!(backend.admit(delayed).await.unwrap().is_none());
        assert!(
            backend
                .authenticate(credentials("alice", "new"))
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            AuthnBackend::get_user(&backend, &original.id())
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            backend
                .unlock_user(admin.login_id, "alice".into())
                .await
                .unwrap(),
            Mutation::Applied
        );
        let replacement = login(&backend, "alice", "new").await;
        assert_ne!(replacement.account_id, original.account_id);
        let pool = SqlitePool::connect(&url).await.unwrap();
        assert_eq!(activity(&pool, "alice").await.4, None);
        backend.shutdown().await.unwrap();
        let backend = lifecycle_open(&url, None, None).await;
        assert!(
            AuthnBackend::get_user(&backend, &original.id())
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            login(&backend, "alice", "new").await.account_id,
            replacement.account_id
        );
        backend.shutdown().await.unwrap();
        pool.close().await;
    }
}
