// Included inside delivery::tests to reuse its controlled Sink and real owner.
mod extended {
    use super::*;
    use crate::auth::Mutation;

    const KINDS: [DeliveryKind; 2] = [DeliveryKind::TargetedJson, DeliveryKind::Ccb1];
    const OPAQUE: &[u8] = b"CCB1\x00\x00\x00\x43{\"type\":\"files\",\"metadata\":{\"contentSizeBytes\":4},\"encrypted\":true}\x00\xff\x80\x00";

    fn body(kind: DeliveryKind) -> Bytes {
        match kind {
            DeliveryKind::TargetedJson => Bytes::from_static(br#"{"payload":"targeted"}"#),
            DeliveryKind::Ccb1 => Bytes::from_static(OPAQUE),
            DeliveryKind::LegacyJson => unreachable!(),
        }
    }

    async fn login(backend: &Backend, username: &str) -> usize {
        backend
            .authenticate(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: username.into(),
                password: hex::encode(Sha3_512::digest(b"secret")),
            })
            .await
            .unwrap()
            .unwrap()
            .login_id
    }

    async fn connection(
        backend: &Backend,
        login: usize,
        updates: bool,
    ) -> (SocketHandle, mpsc::Receiver<Queued>, watch::Receiver<bool>) {
        let (handle, receiver, closed) = backend
            .open_socket(login)
            .await
            .unwrap()
            .unwrap()
            .into_parts();
        assert!(
            backend
                .connect_socket_with_capabilities(
                    &handle,
                    true,
                    None,
                    Capabilities {
                        binary: true,
                        recipient_updates: updates
                    },
                )
                .await
                .unwrap()
        );
        assert!(
            backend
                .subscribe_socket(&handle, "subscription".into())
                .await
                .unwrap()
        );
        (handle, receiver, closed)
    }

    async fn publish(
        backend: &Backend,
        sender: &SocketHandle,
        targets: &[&SocketHandle],
        kind: DeliveryKind,
    ) {
        assert!(
            backend
                .publish_targeted_socket(
                    sender,
                    TargetedPublication {
                        body: body(kind),
                        content_size: Some(4),
                        targets: targets.iter().map(|target| target.session_id()).collect(),
                        kind,
                    }
                )
                .await
                .unwrap()
        );
    }

    async fn barrier(backend: &Backend, target: &SocketHandle) {
        assert!(
            backend
                .queue_control(target, Bytes::from_static(b"barrier"), false)
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn sender_logout_discards_queued_targeted_json_and_ccb1() {
        let (backend, _) = backend().await;
        for kind in KINDS {
            let sender_login = login(&backend, "admin").await;
            let receiver_login = login(&backend, "admin").await;
            let (sender, _rx, _closed) = connection(&backend, sender_login, false).await;
            let (target, receiver, closed) = connection(&backend, receiver_login, false).await;
            let observed = closed.clone();
            let (sink, mut driver) = transport(false, true);
            let writer = tokio::spawn(run_writer(
                backend.clone(),
                target.clone(),
                receiver,
                closed,
                sink,
                encode,
            ));
            publish(&backend, &sender, &[&target], kind).await;
            assert_eq!(driver.event().await, Event::Ready);
            backend.revoke_login(sender_login).await.unwrap();
            assert!(!*observed.borrow());
            barrier(&backend, &target).await;
            driver.ready();
            assert_eq!(driver.started().await, b"barrier"[..], "{kind:?}");
            backend.disconnect_socket(&target).await.unwrap();
            writer.await.unwrap();
        }
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn admitted_split_slot_remains_allowed_but_queued_targeted_frames_are_rechecked() {
        let (backend, _) = backend().await;
        for kind in KINDS {
            let sender_login = login(&backend, "admin").await;
            let target_login = login(&backend, "admin").await;
            let (sender, _rx, _closed) = connection(&backend, sender_login, false).await;
            let (target, receiver, closed) = connection(&backend, target_login, false).await;
            let (transport, mut driver) = transport(false, true);
            // Exactly the split sink used by the websocket adapter: its slot
            // can be admitted before the underlying transport becomes ready.
            let (sink, stream) = transport.split();
            let writer = tokio::spawn(run_writer(
                backend.clone(),
                target.clone(),
                receiver,
                closed,
                sink,
                encode,
            ));
            publish(&backend, &sender, &[&target], kind).await;
            assert_eq!(driver.event().await, Event::Ready);
            publish(&backend, &sender, &[&target], kind).await;
            backend.revoke_login(sender_login).await.unwrap();
            barrier(&backend, &target).await;
            driver.ready();
            assert_eq!(driver.started().await, body(kind));
            assert_eq!(driver.started().await, b"barrier"[..]);
            backend.disconnect_socket(&target).await.unwrap();
            writer.await.unwrap();
            drop(stream);
        }
        backend.shutdown().await.unwrap();
    }

    #[derive(Clone, Copy, Debug)]
    enum Revoke {
        Logout,
        Password,
        Delete,
    }

    #[tokio::test]
    async fn target_revocation_cancels_waiting_ready_and_flush_for_both_delivery_types() {
        let (backend, admin) = backend().await;
        let mut sequence = 0;
        for kind in KINDS {
            for revoke in [Revoke::Logout, Revoke::Password, Revoke::Delete] {
                for admitted in [false, true] {
                    sequence += 1;
                    let username = format!("extended{sequence}");
                    assert_eq!(
                        backend
                            .create_user(
                                admin,
                                username.clone(),
                                hex::encode(Sha3_512::digest(b"secret")),
                                "USER".into(),
                                true
                            )
                            .await
                            .unwrap(),
                        Mutation::Applied
                    );
                    let sender_login = login(&backend, &username).await;
                    let target_login = login(&backend, &username).await;
                    let (sender, _rx, _closed) = connection(&backend, sender_login, false).await;
                    let (target, receiver, closed) =
                        connection(&backend, target_login, false).await;
                    let observed = closed.clone();
                    let (sink, mut driver) = transport(admitted, !admitted);
                    let writer = tokio::spawn(run_writer(
                        backend.clone(),
                        target.clone(),
                        receiver,
                        closed,
                        sink,
                        encode,
                    ));
                    publish(&backend, &sender, &[&target], kind).await;
                    if admitted {
                        assert_eq!(driver.started().await, body(kind));
                        assert_eq!(driver.event().await, Event::Flush);
                    } else {
                        assert_eq!(driver.event().await, Event::Ready);
                    }
                    // A second frame remains queued while the first waits on a
                    // controlled transport phase. Revoke cannot wait behind it.
                    publish(&backend, &sender, &[&target], kind).await;
                    match revoke {
                        Revoke::Logout => backend.revoke_login(target_login).await.unwrap(),
                        Revoke::Password => assert_eq!(
                            backend
                                .change_password(
                                    admin,
                                    Some(username.clone()),
                                    "replacement digest".into()
                                )
                                .await
                                .unwrap(),
                            Mutation::Applied
                        ),
                        Revoke::Delete => assert_eq!(
                            backend.delete_user(admin, username.clone()).await.unwrap(),
                            Mutation::Applied
                        ),
                    }
                    assert!(*observed.borrow(), "{kind:?} {revoke:?} {admitted}");
                    tokio::time::timeout(Duration::from_secs(1), writer)
                        .await
                        .unwrap()
                        .unwrap();
                    assert_eq!(driver.event().await, Event::Dropped);
                    assert!(
                        backend
                            .admit_write(&target, Authorization::Control)
                            .await
                            .unwrap()
                            .is_none()
                    );
                }
            }
        }
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn resubscribe_drops_waiting_targeted_effect_and_allows_fresh_publication() {
        let (backend, logged_in) = backend().await;
        for kind in KINDS {
            let (sender, _rx, _closed) = connection(&backend, logged_in, false).await;
            let (target, receiver, closed) = connection(&backend, logged_in, false).await;
            let (sink, mut driver) = transport(false, true);
            let writer = tokio::spawn(run_writer(
                backend.clone(),
                target.clone(),
                receiver,
                closed,
                sink,
                encode,
            ));
            publish(&backend, &sender, &[&target], kind).await;
            assert_eq!(driver.event().await, Event::Ready);
            assert!(
                backend
                    .unsubscribe_socket(&target, "subscription".into())
                    .await
                    .unwrap()
            );
            assert!(
                backend
                    .subscribe_socket(&target, "subscription".into())
                    .await
                    .unwrap()
            );
            publish(&backend, &sender, &[&target, &target], kind).await;
            barrier(&backend, &target).await;
            driver.ready();
            assert_eq!(driver.started().await, body(kind));
            // Exactly one fresh delivery despite repeated target IDs, and no
            // revival of the old internal SubscriptionId.
            assert_eq!(driver.started().await, b"barrier"[..]);
            backend.disconnect_socket(&target).await.unwrap();
            writer.await.unwrap();
        }
        backend.shutdown().await.unwrap();
    }

    fn open(
        core: &mut Core,
        network: &mut Network,
        login: usize,
        account: u64,
        updates: bool,
    ) -> OpenedSocket {
        let opened = network.open(login, account).unwrap();
        assert!(network.connect_with_capabilities(
            core,
            opened.id,
            true,
            None,
            Capabilities {
                binary: true,
                recipient_updates: updates
            }
        ));
        assert!(network.subscribe(core, opened.id, "subscription".into()));
        opened
    }

    fn snapshot(queued: &Queued) -> serde_json::Value {
        let Outbound::Clipboard { body, binary, .. } = &queued.outbound else {
            panic!("expected snapshot")
        };
        assert!(!binary);
        let snapshot: serde_json::Value = serde_json::from_slice(body).unwrap();
        assert_eq!(snapshot["_cc_control"], "relay-recipients");
        snapshot
    }

    #[test]
    fn snapshot_revision_subscription_and_revoke_are_rechecked_at_admission() {
        let mut core = Core::default();
        core.register_login(UserId(1), AuthEventId(1));
        core.register_login(UserId(2), AuthEventId(2));
        let mut network = Network::default();
        let mut observer = open(&mut core, &mut network, 0, 1, true);
        let mut legacy = open(&mut core, &mut network, 0, 1, false);
        let mut outsider = open(&mut core, &mut network, 1, 2, true);
        network.flush_updates(&mut core);
        let old = observer.receiver.try_recv().unwrap();
        let old_snapshot = snapshot(&old);
        assert_eq!(old_snapshot["recipients"].as_array().unwrap().len(), 2);
        assert_eq!(
            snapshot(&outsider.receiver.try_recv().unwrap())["recipients"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(legacy.receiver.try_recv().is_err());
        let ticket = network
            .admit(&core, observer.id, old.authorization, deadline())
            .unwrap();
        network.disconnect(&mut core, legacy.id);
        network.flush_updates(&mut core);
        assert!(
            ticket
                .start(|| panic!("outdated membership admitted"))
                .is_none()
        );
        assert!(
            network
                .admit(&core, observer.id, old.authorization, deadline())
                .is_none()
        );
        let current = observer.receiver.try_recv().unwrap();
        assert_eq!(
            snapshot(&current)["recipients"].as_array().unwrap().len(),
            1
        );
        assert!(
            snapshot(&current)["revision"].as_u64().unwrap()
                > old_snapshot["revision"].as_u64().unwrap()
        );
        assert!(
            network
                .admit(&core, observer.id, current.authorization, deadline())
                .is_some()
        );
        network.unsubscribe(&mut core, observer.id, "subscription");
        network.subscribe(&mut core, observer.id, "subscription".into());
        network.flush_updates(&mut core);
        assert!(
            network
                .admit(&core, observer.id, current.authorization, deadline())
                .is_none()
        );
        let fresh = observer.receiver.try_recv().unwrap();
        let ticket = network
            .admit(&core, observer.id, fresh.authorization, deadline())
            .unwrap();
        network.revoke_login(&mut core, 0);
        network.flush_updates(&mut core);
        assert!(
            network
                .admit(&core, observer.id, fresh.authorization, deadline())
                .is_none()
        );
        assert!(
            ticket
                .start(|| panic!("revoked recipient update admitted"))
                .is_none()
        );
        assert!(!*outsider.closed.borrow());
    }

    #[tokio::test]
    async fn queued_snapshot_is_replaced_by_latest_before_writer_admission() {
        let (backend, login) = backend().await;
        let (observer, receiver, closed) = connection(&backend, login, true).await;
        let (sink, mut driver) = transport(false, true);
        let writer = tokio::spawn(run_writer(
            backend.clone(),
            observer.clone(),
            receiver,
            closed,
            sink,
            encode,
        ));
        assert_eq!(driver.event().await, Event::Ready);
        let (peer, _rx, _closed) = connection(&backend, login, false).await;
        barrier(&backend, &observer).await;
        driver.ready();
        let latest: serde_json::Value = serde_json::from_slice(&driver.started().await).unwrap();
        let ids: HashSet<_> = latest["recipients"]
            .as_array()
            .unwrap()
            .iter()
            .map(|peer| peer["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            HashSet::from([observer.session_id().as_str(), peer.session_id().as_str()])
        );
        assert_eq!(driver.started().await, b"barrier"[..]);
        backend.disconnect_socket(&observer).await.unwrap();
        writer.await.unwrap();
        backend.shutdown().await.unwrap();
    }

    #[test]
    fn recipient_updates_share_count_and_byte_budgets_and_close_only_slow_peer() {
        let mut core = Core::default();
        core.register_login(UserId(1), AuthEventId(1));
        let mut network = Network::default();
        let slow = open(&mut core, &mut network, 0, 1, true);
        let mut fast = open(&mut core, &mut network, 0, 1, true);
        for _ in 0..CONNECTION_MESSAGES {
            network.refresh_updates(&mut core);
            while let Ok(item) = fast.receiver.try_recv() {
                drop(item);
            }
        }
        assert!(!*slow.closed.borrow());
        assert_eq!(
            network.process.messages.available_permits(),
            PROCESS_MESSAGES - CONNECTION_MESSAGES
        );
        assert!(network.process.bytes.available_permits() < PROCESS_BYTES);
        network.refresh_updates(&mut core);
        assert!(*slow.closed.borrow());
        assert!(!*fast.closed.borrow());
        let mut latest = None;
        while let Ok(item) = fast.receiver.try_recv() {
            latest = Some(snapshot(&item));
        }
        assert_eq!(latest.unwrap()["recipients"].as_array().unwrap().len(), 1);
        drop(slow);
        assert_eq!(
            network.process.messages.available_permits(),
            PROCESS_MESSAGES
        );
        assert_eq!(network.process.bytes.available_permits(), PROCESS_BYTES);
    }

    #[tokio::test]
    async fn aborted_extended_writer_and_shutdown_clean_up_without_transport_progress() {
        let (backend, login) = backend().await;
        let mut handles = Vec::new();
        for kind in KINDS {
            let (sender, _rx, _closed) = connection(&backend, login, false).await;
            let (target, receiver, closed) = connection(&backend, login, false).await;
            let id = target.id();
            let (sink, mut driver) = transport(true, false);
            publish(&backend, &sender, &[&target], kind).await;
            let writer = tokio::spawn(run_writer(
                backend.clone(),
                target,
                receiver,
                closed,
                sink,
                encode,
            ));
            assert_eq!(driver.started().await, body(kind));
            writer.abort();
            assert!(writer.await.unwrap_err().is_cancelled());
            assert!(backend.test_socket_absent(id).await);
            assert_eq!(driver.event().await, Event::Flush);
            assert_eq!(driver.event().await, Event::Dropped);
            handles.push(sender);
        }
        // A pending control snapshot is subject to the same cancellation path.
        let (observer, receiver, closed) = connection(&backend, login, true).await;
        let observed = closed.clone();
        let (sink, mut driver) = transport(false, true);
        let writer = tokio::spawn(run_writer(
            backend.clone(),
            observer.clone(),
            receiver,
            closed,
            sink,
            encode,
        ));
        assert_eq!(driver.event().await, Event::Ready);
        backend.close_sockets().await.unwrap();
        assert!(*observed.borrow());
        tokio::time::timeout(Duration::from_secs(1), writer)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(driver.event().await, Event::Dropped);
        assert!(backend.open_socket(login).await.unwrap().is_none());
        backend.shutdown().await.unwrap();
    }

    #[test]
    fn snapshot_revision_exhaustion_closes_instead_of_reusing_revision() {
        let mut core = Core::default();
        core.register_login(UserId(1), AuthEventId(1));
        let mut network = Network::default();
        let observer = open(&mut core, &mut network, 0, 1, true);
        network.updates_revision = (1u64 << 53) - 1;
        network.flush_updates(&mut core);
        assert!(*observer.closed.borrow());
        assert!(!network.accepting);
        assert!(network.sockets.is_empty());
        assert!(network.dirty_accounts.is_empty());
    }

    #[tokio::test]
    async fn recipient_update_ticket_expires_when_any_listed_login_expires() {
        let backend = Backend::open(
            "sqlite::memory:",
            Some(Bootstrap {
                username: "admin".into(),
                password: "secret".into(),
            }),
            Duration::from_secs(10),
        )
        .await
        .unwrap();
        let observer_login = login(&backend, "admin").await;
        let peer_login = login(&backend, "admin").await;
        let (observer, mut receiver, _closed) = connection(&backend, observer_login, true).await;
        let (_peer, _peer_rx, peer_closed) = connection(&backend, peer_login, false).await;
        // A real owner command confirms the subscription transition and its
        // snapshot generation completed before examining the bounded queue.
        assert!(backend.recipients(observer_login).await.unwrap().is_some());
        let mut latest = receiver.try_recv().unwrap();
        while let Ok(item) = receiver.try_recv() {
            latest = item;
        }
        assert_eq!(snapshot(&latest)["recipients"].as_array().unwrap().len(), 2);
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(9)).await;
        assert!(backend.get_user(&observer_login).await.unwrap().is_some());
        let ticket = backend
            .admit_write(&observer, latest.authorization)
            .await
            .unwrap()
            .unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        // No owner transition has run yet. A gate revision alone cannot detect
        // clock expiry; the snapshot ticket must include its listed peers' TTLs.
        assert!(
            ticket
                .start(|| panic!("expired peer snapshot entered sink"))
                .is_none()
        );
        let current = backend.recipients(observer_login).await.unwrap().unwrap();
        assert_eq!(current["recipients"].as_array().unwrap().len(), 1);
        assert!(*peer_closed.borrow());
        // Reap the revoked socket before selecting the latest revision; cleanup
        // may legitimately enqueue another snapshot with the same membership.
        assert!(backend.get_user(&observer_login).await.unwrap().is_some());
        let mut fresh = receiver.try_recv().unwrap();
        while let Ok(item) = receiver.try_recv() {
            fresh = item;
        }
        assert_eq!(snapshot(&fresh)["recipients"], current["recipients"]);
        assert!(
            backend
                .admit_write(&observer, fresh.authorization)
                .await
                .unwrap()
                .is_some()
        );
        tokio::time::resume();
        backend.shutdown().await.unwrap();
    }

    #[test]
    fn target_identity_is_canonical_and_bound_to_this_process_epoch() {
        let mut first_core = Core::default();
        first_core.register_login(UserId(1), AuthEventId(1));
        let mut first = Network::default();
        let _first_sender = open(&mut first_core, &mut first, 0, 1, false);
        let first_target = open(&mut first_core, &mut first, 0, 1, false);

        let mut core = Core::default();
        core.register_login(UserId(1), AuthEventId(1));
        let mut network = Network::default();
        let sender = open(&mut core, &mut network, 0, 1, false);
        let mut target = open(&mut core, &mut network, 0, 1, false);
        assert_eq!(first_target.id, target.id);
        assert_ne!(first.epoch, network.epoch);
        for kind in KINDS {
            let invalid = [
                format!("{}-{}", first.epoch, first_target.id.0),
                format!("{}-0{}", network.epoch, target.id.0),
                format!("{}-+{}", network.epoch, target.id.0),
                format!("{}-+0{}", network.epoch, target.id.0),
                format!("socket-{}", target.id.0),
                format!("{}-0", network.epoch),
            ];
            assert!(network.publish_targeted(
                &mut core,
                sender.id,
                TargetedPublication {
                    body: body(kind),
                    content_size: Some(4),
                    targets: invalid.to_vec(),
                    kind,
                }
            ));
            assert!(target.receiver.try_recv().is_err());
            assert!(network.publish_targeted(
                &mut core,
                sender.id,
                TargetedPublication {
                    body: body(kind),
                    content_size: Some(4),
                    targets: vec![format!("{}-{}", network.epoch, target.id.0)],
                    kind,
                }
            ));
            let queued = target.receiver.try_recv().unwrap();
            assert!(
                network
                    .admit(&core, target.id, queued.authorization, deadline())
                    .is_some()
            );
            let Outbound::Clipboard {
                body: actual,
                binary,
                ..
            } = queued.outbound
            else {
                panic!()
            };
            assert_eq!(actual, body(kind));
            assert_eq!(binary, kind == DeliveryKind::Ccb1);
        }
    }

    #[test]
    fn targeted_wire_bytes_and_inflight_reservations_are_independent_of_content_size() {
        for kind in KINDS {
            let mut core = Core::default();
            core.register_login(UserId(1), AuthEventId(1));
            let mut network = Network::default();
            let sender = open(&mut core, &mut network, 0, 1, false);
            let mut target = open(&mut core, &mut network, 0, 1, false);
            let target_id = format!("{}-{}", network.epoch, target.id.0);
            let body = match kind {
                DeliveryKind::Ccb1 => {
                    let mut bytes = OPAQUE.to_vec();
                    bytes.resize(CONNECTION_BYTES / 2, 255);
                    // Large opaque ciphertext with a small original-size hint
                    // is legal. Transport accounting must charge actual bytes.
                    assert_eq!(crate::ccb1::decode(&bytes), Ok(4));
                    Bytes::from(bytes)
                }
                DeliveryKind::TargetedJson => Bytes::from(format!(
                    r#"{{"payload":"{}"}}"#,
                    "x".repeat(CONNECTION_BYTES / 2)
                )),
                DeliveryKind::LegacyJson => unreachable!(),
            };
            assert!(network.publish_targeted(
                &mut core,
                sender.id,
                TargetedPublication {
                    body: body.clone(),
                    content_size: Some(4),
                    targets: vec![target_id.clone()],
                    kind,
                }
            ));
            let inflight = target.receiver.try_recv().unwrap();
            assert!(network.publish_targeted(
                &mut core,
                sender.id,
                TargetedPublication {
                    body,
                    content_size: Some(4),
                    targets: vec![target_id],
                    kind,
                }
            ));
            assert!(*target.closed.borrow());
            assert!(network.process.bytes.available_permits() < PROCESS_BYTES);
            drop(inflight);
            drop(target);
            assert_eq!(
                network.process.messages.available_permits(),
                PROCESS_MESSAGES
            );
            assert_eq!(network.process.bytes.available_permits(), PROCESS_BYTES);
        }
    }
}
