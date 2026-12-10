// Included in delivery::tests: use its controlled transport and production writer.
mod account_controls {
    use super::*;
    use crate::auth::{AccountChange, LogoutResult, LogoutScope, Mutation};

    #[tokio::test]
    async fn queued_delivery_cannot_start_after_any_account_revocation_ack() {
        for operation in [
            "self-logout",
            "admin-logout",
            "global",
            "rename",
            "disable",
            "enable",
        ] {
            let (backend, admin) = backend().await;
            assert_eq!(
                backend
                    .create_user(
                        admin,
                        "alice".into(),
                        hex::encode(Sha3_512::digest(b"secret")),
                        "USER".into(),
                        true
                    )
                    .await
                    .unwrap(),
                Mutation::Applied
            );
            let mut logins = Vec::new();
            for _ in 0..2 {
                logins.push(
                    backend
                        .authenticate(Credentials {
                            client_ip: "127.0.0.1".parse().unwrap(),
                            username: "alice".into(),
                            password: hex::encode(Sha3_512::digest(b"secret")),
                        })
                        .await
                        .unwrap()
                        .unwrap()
                        .login_id,
                );
            }
            let (sender, _queue, _) = connection(&backend, logins[0]).await;
            let (target, receiver, closed) = connection(&backend, logins[1]).await;
            let (sink, mut driver) = transport(false, true);
            let writer = tokio::spawn(run_writer(
                backend.clone(),
                target.clone(),
                receiver,
                closed,
                sink,
                encode,
            ));
            backend
                .publish_socket(&sender, Bytes::from_static(b"queued before mutation"), None)
                .await
                .unwrap();
            assert_eq!(driver.event().await, Event::Ready);
            match operation {
                "rename" | "disable" | "enable" => {
                    let change = match operation {
                        "rename" => AccountChange::Rename("renamed".into()),
                        "enable" => AccountChange::Enabled(true),
                        _ => AccountChange::Enabled(false),
                    };
                    assert_eq!(
                        backend
                            .change_account(admin, "alice".into(), change)
                            .await
                            .unwrap(),
                        Mutation::Applied
                    );
                }
                _ => {
                    let (actor, scope) = match operation {
                        "self-logout" => (logins[0], LogoutScope::CurrentUser),
                        "global" => (admin, LogoutScope::All),
                        _ => (admin, LogoutScope::User("alice".into())),
                    };
                    assert!(matches!(
                        backend.logout_sessions(actor, scope).await.unwrap(),
                        LogoutResult::LoggedOut(_)
                    ));
                }
            }
            // Writer was parked in poll_ready. Once revocation is acknowledged,
            // neither releasing backpressure nor a stale admission ticket can send.
            driver.ready();
            tokio::time::timeout(Duration::from_secs(2), writer)
                .await
                .unwrap()
                .unwrap();
            while let Ok(event) = driver.events.try_recv() {
                assert!(
                    !matches!(event, Event::Started(_)),
                    "{operation} admitted a stale frame"
                );
            }
            assert!(
                backend
                    .admit_write(&target, Authorization::Control)
                    .await
                    .unwrap()
                    .is_none()
            );
            backend.shutdown().await.unwrap();
        }
    }

    #[tokio::test]
    async fn rename_and_status_invalidate_previously_issued_writer_tickets() {
        for change in [
            AccountChange::Rename("renamed".into()),
            AccountChange::Enabled(false),
            AccountChange::Enabled(true),
        ] {
            let (backend, admin) = backend().await;
            let (socket, _receiver, _closed) = connection(&backend, admin).await;
            let ticket = backend
                .admit_write(&socket, Authorization::Control)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                backend
                    .change_account(admin, "admin".into(), change)
                    .await
                    .unwrap(),
                Mutation::Applied
            );
            assert_eq!(
                ticket.start(|| panic!("stale writer admission")),
                None::<()>
            );
            backend.shutdown().await.unwrap();
        }
    }
}
