#[tokio::test]
async fn lockout_denial_precedes_hash_queue_and_does_not_wait_for_a_hash_slot() {
    let mut policy = crate::login_policy::defaults();
    policy.attempts = 1;
    let backend = Backend::open_with_policy(
        "sqlite::memory:",
        Some(Bootstrap {
            username: "admin".into(),
            password: "bootstrap secret".into(),
        }),
        TTL,
        false,
        policy,
    )
    .await
    .unwrap();
    assert!(
        backend
            .authenticate(credentials("admin", "wrong"))
            .await
            .unwrap()
            .is_none()
    );
    let all_slots = backend
        .hash_slots
        .clone()
        .acquire_many_owned(HASH_CONCURRENCY as u32)
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(
            Duration::from_secs(1),
            backend.authenticate(credentials("admin", "bootstrap secret"))
        )
        .await
        .expect("denied policy must not wait for password capacity")
        .unwrap()
        .is_none()
    );
    drop(all_slots);
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn success_tickets_are_single_use_and_cannot_cross_auth_owners() {
    let backend = open("sqlite::memory:").await;
    let foreign = open("sqlite::memory:").await;
    let verified = backend
        .verify_credentials(credentials("admin", "bootstrap secret"))
        .await
        .unwrap()
        .unwrap();
    // Both cores have the same fresh user/IP/serial tuple. Only owner binding
    // prevents a foreign callback from consuming this independently issued ticket.
    let foreign_verified = foreign
        .verify_credentials(credentials("admin", "bootstrap secret"))
        .await
        .unwrap()
        .unwrap();
    let copy = |v: &VerifiedLogin| VerifiedLogin {
        activity: v.activity.clone(),
        account: VerifiedAccount(v.account.0.clone()),
        ticket: v.ticket,
        owner: v.owner.clone(),
    };
    assert!(foreign.admit(copy(&verified)).await.unwrap().is_none());
    assert!(foreign.admit(foreign_verified).await.unwrap().is_some());
    let replay = copy(&verified);
    assert!(backend.admit(verified).await.unwrap().is_some());
    assert!(backend.admit(replay).await.unwrap().is_none());
    foreign.shutdown().await.unwrap();
    backend.shutdown().await.unwrap();
}
