//! HTTP and session admission tests with explicit policy time and hash barriers.
use super::*;

fn settings() -> Config {
    let mut c = config();
    c.lockout.attempts = 2;
    c.lockout.base_seconds = 10;
    c.lockout.retention_seconds = 5;
    c
}

async fn create(admin: &mut Client, name: &str) {
    let response = admin
        .send(
            "POST",
            "/admin/register-user",
            "application/json",
            json!({
                "username":name,"password":digest("secret"),"role":"USER"
            })
            .to_string(),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
}

async fn unlock(admin: &mut Client, name: &str) {
    let response = admin
        .send(
            "PUT",
            "/admin/unlock-user",
            "application/json",
            json!({"username":name}).to_string(),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, "User unlocked successfully");
}

async fn fresh() -> (Backend, Router, Client) {
    fresh_with_persistence(false).await
}

async fn fresh_with_persistence(persistent: bool) -> (Backend, Router, Client) {
    let mut config = settings();
    config.session_persistence = persistent;
    let (backend, router) = setup(&config).await;
    backend.policy_time(100, 0).await;
    let mut admin = Client::new(router.clone());
    admin.login(PASSWORD, "/").await;
    create(&mut admin, "alice").await;
    (backend, router, admin)
}

#[tokio::test]
async fn lockout_threshold_success_expiry_and_escalation_are_http_observable() {
    let (backend, router, mut admin) = fresh().await;
    let mut client = Client::new(router.clone());
    client.login_as("alice", "wrong", "/login?error").await;
    // The triggering second attempt is admitted and success removes its lock.
    client.login_as("alice", "secret", "/").await;
    let mut client = Client::new(router.clone());
    client.login_as("alice", "wrong", "/login?error").await;
    client.login_as("alice", "wrong", "/login?error").await;
    client.login_as("alice", "secret", "/login?error").await;
    assert_eq!(
        client
            .send("GET", "/whoami", "", String::new())
            .await
            .status(),
        StatusCode::FOUND
    );
    backend.policy_time(120, 0).await;
    client.login_as("alice", "secret", "/login?error").await; // equality is locked
    backend.policy_time(121, 0).await;
    client.login_as("alice", "wrong", "/login?error").await;
    client.login_as("alice", "wrong", "/login?error").await; // second lock: +40
    backend.policy_time(161, 0).await;
    client.login_as("alice", "secret", "/login?error").await;
    unlock(&mut admin, "alice").await;
    client.login_as("alice", "secret", "/").await;
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn untrusted_forwarding_cannot_change_the_policy_key() {
    let (backend, router, _) = fresh().await;
    let mut client = Client::new(router);
    for value in ["192.0.2.1", "192.0.2.2"] {
        client
            .forwarded
            .insert("x-forwarded-for", value.parse().unwrap());
        client
            .forwarded
            .insert("forwarded", format!("for={value}").parse().unwrap());
        client.forwarded.insert("x-real-ip", value.parse().unwrap());
        client.login_as("alice", "wrong", "/login?error").await;
    }
    client
        .forwarded
        .insert("x-forwarded-for", "192.0.2.3".parse().unwrap());
    client.login_as("alice", "secret", "/login?error").await;
    client.peer = "[::ffff:127.0.0.1]:5678".parse().unwrap();
    client.login_as("alice", "secret", "/login?error").await;
    client.peer = "[::127.0.0.1]:5678".parse().unwrap();
    client.login_as("alice", "secret", "/").await; // distinct IPv6 identity
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn trusted_chain_unique_ip_trigger_and_success_preserves_other_ip_locks() {
    let mut c = settings();
    c.lockout.unique_ips = 2;
    c.trusted_proxies =
        crate::login_policy::TrustedProxies::parse("127.0.0.1, 192.0.2.254").unwrap();
    let (backend, router) = setup(&c).await;
    backend.policy_time(100, 0).await;
    let mut admin = Client::new(router.clone());
    admin.login(PASSWORD, "/").await;
    create(&mut admin, "alice").await;
    let mut client = Client::new(router.clone());
    client
        .forwarded
        .insert("x-forwarded-for", "spoofed, 192.0.2.1".parse().unwrap());
    client.login_as("alice", "secret", "/login?error").await;
    assert_eq!(
        client
            .send("GET", "/whoami", "", String::new())
            .await
            .status(),
        StatusCode::FOUND
    );
    client
        .forwarded
        .insert("x-forwarded-for", "192.0.2.1, 192.0.2.254".parse().unwrap());
    client.login_as("alice", "wrong", "/login?error").await;
    client.login_as("alice", "wrong", "/login?error").await;
    // Spoofed left prefix is ignored beyond first untrusted hop.
    client.forwarded.insert(
        "x-forwarded-for",
        "198.51.100.1, 192.0.2.1, 192.0.2.254".parse().unwrap(),
    );
    client.login_as("alice", "secret", "/login?error").await;
    client
        .forwarded
        .insert("x-forwarded-for", "192.0.2.2".parse().unwrap());
    client.login_as("alice", "secret", "/").await;
    let mut client = Client::new(router);
    client
        .forwarded
        .insert("x-forwarded-for", "192.0.2.1".parse().unwrap());
    client.login_as("alice", "secret", "/login?error").await; // other IP survived success
    for ip in ["192.0.2.2", "192.0.2.3"] {
        client
            .forwarded
            .insert("x-forwarded-for", ip.parse().unwrap());
        client.login_as("alice", "wrong", "/login?error").await;
    }
    client
        .forwarded
        .insert("x-forwarded-for", "192.0.2.4".parse().unwrap());
    client.login_as("alice", "secret", "/login?error").await; // user-wide lock
    backend.policy_time(110, 0).await;
    client.login_as("alice", "secret", "/login?error").await;
    backend.policy_time(111, 0).await;
    client.login_as("alice", "secret", "/").await;
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn unknown_names_and_capacity_fail_closed_until_bounded_cleanup() {
    let mut c = settings();
    c.lockout.max_users = 2;
    let (backend, router) = setup(&c).await;
    backend.policy_time(100, 0).await;
    let mut admin = Client::new(router.clone());
    admin.login(PASSWORD, "/").await;
    let mut client = Client::new(router);
    client.login_as("future", "wrong", "/login?error").await;
    client.login_as("future", "wrong", "/login?error").await;
    create(&mut admin, "future").await;
    create(&mut admin, "alice").await;
    client.login_as("future", "secret", "/login?error").await;
    client.login_as("alice", "secret", "/login?error").await; // full intern table
    backend.policy_time(105, 64).await; // exact retention boundary: refuse
    client.login_as("alice", "secret", "/login?error").await;
    backend.policy_time(106, 0).await;
    backend.policy_time(106, 1).await; // only admin slot eligible; active future lock retained
    client.login_as("alice", "secret", "/").await;
    client.login_as("future", "secret", "/login?error").await;
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn ip_capacity_denial_cannot_admit_correct_credentials() {
    let mut c = settings();
    c.lockout.max_ips = 1;
    let (backend, router) = setup(&c).await;
    let mut admin = Client::new(router.clone());
    admin.login(PASSWORD, "/").await;
    create(&mut admin, "alice").await;
    create(&mut admin, "bob").await;
    let mut client = Client::new(router);
    client.login_as("unknown", "wrong", "/login?error").await;
    client.login_as("alice", "secret", "/login?error").await;
    unlock(&mut admin, "unknown").await; // clears deadlines, not allocated history
    client.login_as("bob", "secret", "/login?error").await;
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn stale_password_results_never_reset_policy_or_admit_sessions() {
    for (persistent, transition) in [false, true].into_iter().flat_map(|persistent| {
        [
            "attempt", "blocked", "unlock", "cleanup", "rename", "delete", "password", "status",
            "foreign",
        ]
        .into_iter()
        .map(move |transition| (persistent, transition))
    }) {
        let (backend, router, mut admin) = fresh_with_persistence(persistent).await;
        let (reached, release) = backend.hold_verification("alice").await;
        let mut old = Client::new(router.clone());
        let accepted = transition == "foreign";
        let pending = tokio::spawn(async move {
            old.login_as(
                "alice",
                "secret",
                if accepted { "/" } else { "/login?error" },
            )
            .await;
            let status = old.send("GET", "/whoami", "", String::new()).await.status();
            assert_eq!(
                status,
                if accepted {
                    StatusCode::OK
                } else {
                    StatusCode::FOUND
                }
            );
        });
        tokio::time::timeout(Duration::from_secs(15), reached)
            .await
            .unwrap()
            .unwrap();
        let mut later = Client::new(router);
        match transition {
            "attempt" | "blocked" => {
                later.login_as("alice", "wrong", "/login?error").await;
                if transition == "blocked" {
                    later.login_as("alice", "secret", "/login?error").await;
                }
            }
            "unlock" => unlock(&mut admin, "alice").await,
            "cleanup" => {
                backend.policy_time(106, 64).await;
                later.login_as("alice", "wrong", "/login?error").await; // same slot, new ticket namespace
            }
            "foreign" => later.login_as("unrelated", "wrong", "/login?error").await,
            _ => {
                let (method, path, payload) = match transition {
                    "rename" => (
                        "PUT",
                        "/admin/update-username",
                        json!({"oldUsername":"alice","newUsername":"renamed"}),
                    ),
                    "delete" => ("DELETE", "/admin/delete-user", json!({"username":"alice"})),
                    "password" => (
                        "PUT",
                        "/admin/update-user-password",
                        json!({"username":"alice","newPassword":digest("new")}),
                    ),
                    "status" => (
                        "PUT",
                        "/admin/toggle-user-status",
                        json!({"username":"alice","enabled":true}),
                    ),
                    _ => unreachable!(),
                };
                assert_eq!(
                    admin
                        .send(method, path, "application/json", payload.to_string())
                        .await
                        .status(),
                    StatusCode::OK
                );
                if transition == "password" || transition == "status" {
                    later.login_as("alice", "wrong", "/login?error").await;
                }
            }
        }
        release.send(()).unwrap();
        pending.await.unwrap();
        if matches!(transition, "attempt" | "blocked" | "password" | "status") {
            later
                .login_as(
                    "alice",
                    if transition == "password" {
                        "new"
                    } else {
                        "secret"
                    },
                    "/login?error",
                )
                .await;
        }
        backend.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn saturated_deadline_requires_explicit_unlock_over_http() {
    let (backend, router, mut admin) = fresh().await;
    backend.policy_time(u64::MAX - 1, 0).await;
    let mut client = Client::new(router);
    client.login_as("alice", "wrong", "/login?error").await;
    client.login_as("alice", "wrong", "/login?error").await;
    backend.policy_time(u64::MAX, 64).await;
    client.login_as("alice", "secret", "/login?error").await;
    unlock(&mut admin, "alice").await;
    client.login_as("alice", "secret", "/").await;
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn username_byte_budget_preserves_addressable_registered_accounts() {
    let (backend, router, mut admin) = fresh().await;
    let limit = "é".repeat(crate::login_policy::MAX_USERNAME_BYTES / 2);
    create(&mut admin, &limit).await;
    let mut client = Client::new(router);
    client.login_as(&format!(" {limit}\t"), "secret", "/").await;
    let too_long = format!("{limit}x");
    let response = admin
        .send(
            "POST",
            "/admin/register-user",
            "application/json",
            json!({
                "username":too_long,"password":digest("secret"),"role":"USER"
            })
            .to_string(),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    client.login_as(&too_long, "secret", "/login?error").await;
    backend.shutdown().await.unwrap();
}
