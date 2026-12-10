// Included in auth::tests to exercise the actual owner and verification split.
mod account_controls {
    use super::*;

    #[tokio::test]
    async fn verified_password_cannot_cross_rename_or_disable_enable_barrier() {
        for rename in [false, true] {
            let backend = open("sqlite::memory:").await;
            let (admin, alice) = create_alice(&backend).await;
            let candidate = backend
                .verify_credentials(credentials("alice", "old"))
                .await
                .unwrap()
                .unwrap();
            let sibling = login(&backend, "alice", "old").await;
            let (socket, _queue, closed) = backend
                .open_socket(sibling.login_id)
                .await
                .unwrap()
                .unwrap()
                .into_parts();
            let change = if rename {
                AccountChange::Rename("renamed".into())
            } else {
                AccountChange::Enabled(false)
            };
            assert_eq!(
                backend
                    .change_account(admin.login_id, "alice".into(), change)
                    .await
                    .unwrap(),
                Mutation::Applied
            );
            assert!(backend.admit(candidate).await.unwrap().is_none());
            assert!(*closed.borrow());
            assert!(!backend.connect_socket(&socket, false, None).await.unwrap());
            assert!(backend.get_user(&alice.login_id).await.unwrap().is_none());
            assert!(backend.get_user(&sibling.login_id).await.unwrap().is_none());
            assert!(backend.get_user(&admin.login_id).await.unwrap().is_some());
            assert!(
                backend
                    .authenticate(credentials("alice", "old"))
                    .await
                    .unwrap()
                    .is_none()
            );
            if !rename {
                assert_eq!(
                    backend
                        .change_account(
                            admin.login_id,
                            "alice".into(),
                            AccountChange::Enabled(true)
                        )
                        .await
                        .unwrap(),
                    Mutation::Applied
                );
            }
            let name = if rename { "renamed" } else { "alice" };
            assert_eq!(
                login(&backend, name, "old").await.account_id,
                alice.account_id
            );
            backend.shutdown().await.unwrap();
        }
        // ABA: disabling and re-enabling cannot admit an old verified credential.
        let backend = open("sqlite::memory:").await;
        let (admin, _) = create_alice(&backend).await;
        let candidate = backend
            .verify_credentials(credentials("alice", "old"))
            .await
            .unwrap()
            .unwrap();
        for enabled in [false, true] {
            assert_eq!(
                backend
                    .change_account(
                        admin.login_id,
                        "alice".into(),
                        AccountChange::Enabled(enabled)
                    )
                    .await
                    .unwrap(),
                Mutation::Applied
            );
        }
        assert!(backend.admit(candidate).await.unwrap().is_none());
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn mutation_is_durable_preserves_identity_and_upgrades_existing_database() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("users.sqlite").display());
        let original = open(&url).await;
        let (_, alice) = create_alice(&original).await;
        original.shutdown().await.unwrap();
        // Reopen an already migrated/populated database, without bootstrap.
        let backend = Backend::open(&url, None, TTL).await.unwrap();
        let admin = login(&backend, "admin", "bootstrap secret").await;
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
        backend.shutdown().await.unwrap();
        let reopened = Backend::open(&url, None, TTL).await.unwrap();
        let row = reopened
            .request(|reply| Command::Snapshot("renamed".into(), reply))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.id, alice.account_id);
        assert_eq!(row.version, 2);
        assert!(!row.enabled);
        assert!(
            reopened
                .authenticate(credentials("alice", "old"))
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            reopened
                .authenticate(credentials("renamed", "old"))
                .await
                .unwrap()
                .is_none()
        );
        let admin = login(&reopened, "admin", "bootstrap secret").await;
        assert_eq!(
            reopened
                .change_account(
                    admin.login_id,
                    "renamed".into(),
                    AccountChange::Enabled(true)
                )
                .await
                .unwrap(),
            Mutation::Applied
        );
        assert_eq!(
            login(&reopened, "renamed", "old").await.account_id,
            alice.account_id
        );
        reopened.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn storage_failure_rolls_back_without_mutating_registry_or_revoking() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("users.sqlite").display());
        let backend = open(&url).await;
        let (admin, alice) = create_alice(&backend).await;
        let pool = SqlitePool::connect(&url).await.unwrap();
        // AFTER UPDATE checks rollback of the entire SQL statement, not just a
        // validation error before the database saw the changed values.
        sqlx::query("CREATE TRIGGER fail_account_change AFTER UPDATE OF username,enabled,credential_version ON users BEGIN SELECT RAISE(ABORT, 'injected storage failure'); END").execute(&pool).await.unwrap();
        for change in [
            AccountChange::Rename("renamed".into()),
            AccountChange::Enabled(false),
        ] {
            let candidate = backend
                .verify_credentials(credentials("alice", "old"))
                .await
                .unwrap()
                .unwrap();
            assert!(matches!(
                backend
                    .change_account(admin.login_id, "alice".into(), change)
                    .await,
                Err(Error::Storage(_))
            ));
            assert!(backend.admit(candidate).await.unwrap().is_some());
            assert!(backend.get_user(&alice.login_id).await.unwrap().is_some());
            let row =
                sqlx::query("SELECT username,enabled,credential_version FROM users WHERE id=?")
                    .bind(alice.account_id as i64)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(row.get::<String, _>("username"), "alice");
            assert!(row.get::<bool, _>("enabled"));
            assert_eq!(row.get::<i64, _>("credential_version"), 0);
        }
        sqlx::query("DROP TRIGGER fail_account_change")
            .execute(&pool)
            .await
            .unwrap();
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
        pool.close().await;
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn cancelled_reply_still_commits_and_revokes_before_next_owner_command() {
        let backend = open("sqlite::memory:").await;
        let (admin, alice) = create_alice(&backend).await;
        let (reply, receiver) = oneshot::channel();
        backend
            .tx
            .send(Command::ChangeAccount(
                admin.login_id,
                "alice".into(),
                AccountChange::Rename("renamed".into()),
                reply,
            ))
            .await
            .unwrap();
        drop(receiver);
        // FIFO mailbox barrier, no wall-clock sleeps or scheduling assumption.
        let row = backend
            .request(|reply| Command::Snapshot("renamed".into(), reply))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.version, 1);
        assert_eq!(row.id, alice.account_id);
        assert!(backend.get_user(&alice.login_id).await.unwrap().is_none());
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn permissions_self_admin_cases_and_stale_actor_are_rechecked_by_owner() {
        let backend = open("sqlite::memory:").await;
        let (admin, alice) = create_alice(&backend).await;
        assert_eq!(
            backend
                .change_account(
                    alice.login_id,
                    "alice".into(),
                    AccountChange::Enabled(false)
                )
                .await
                .unwrap(),
            Mutation::Forbidden
        );
        assert_eq!(
            backend
                .change_account(
                    admin.login_id,
                    "admin".into(),
                    AccountChange::Rename("renamed_admin".into())
                )
                .await
                .unwrap(),
            Mutation::Applied
        );
        assert_eq!(
            backend
                .change_account(
                    admin.login_id,
                    "alice".into(),
                    AccountChange::Enabled(false)
                )
                .await
                .unwrap(),
            Mutation::Unauthorized
        );
        let fresh = login(&backend, "renamed_admin", "bootstrap secret").await;
        assert_eq!(fresh.account_id, admin.account_id);
        assert_eq!(fresh.role, Role::Admin);
        assert_eq!(
            backend
                .change_account(
                    fresh.login_id,
                    "renamed_admin".into(),
                    AccountChange::Enabled(false)
                )
                .await
                .unwrap(),
            Mutation::Applied
        );
        assert!(backend.get_user(&fresh.login_id).await.unwrap().is_none());
        assert!(
            backend
                .authenticate(credentials("renamed_admin", "bootstrap secret"))
                .await
                .unwrap()
                .is_none()
        );
        assert!(backend.get_user(&alice.login_id).await.unwrap().is_some());
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn rename_rejects_unaddressable_and_reserved_names_without_revocation() {
        let backend = open("sqlite::memory:").await;
        let (admin, alice) = create_alice(&backend).await;
        for name in [
            "", " alice", "alice\t", "\0alice", "\ralice", "ALICE", "admin", "\u{2003}",
        ] {
            assert_eq!(
                backend
                    .change_account(
                        admin.login_id,
                        "alice".into(),
                        AccountChange::Rename(name.into())
                    )
                    .await
                    .unwrap(),
                Mutation::Invalid
            );
            assert!(backend.get_user(&alice.login_id).await.unwrap().is_some());
        }
        for name in ["missing", "ALICE"] {
            assert_eq!(
                backend
                    .change_account(
                        admin.login_id,
                        name.into(),
                        AccountChange::Rename("new".into())
                    )
                    .await
                    .unwrap(),
                Mutation::Invalid
            );
        }
        backend.shutdown().await.unwrap();
    }
}
