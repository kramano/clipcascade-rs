//! Router-level checks supplement the shared external contract and pure auth tests.
use std::{convert::Infallible, time::Duration};

use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use serde_json::json;
use sha3::{Digest, Sha3_512};
use tokio::sync::oneshot;
use tokio_stream::StreamExt;
use tower::ServiceExt;
use tower_sessions::cookie::Cookie;

use crate::{
    auth::{Backend, Bootstrap},
    config::Config,
    http,
};

const PASSWORD: &str = "router-test-bootstrap-password";

fn config() -> Config {
    Config {
        lifecycle: Default::default(),
        bind: "127.0.0.1:0".parse().unwrap(),
        database_url: "sqlite::memory:".into(),
        bootstrap_username: "admin".into(),
        bootstrap_password_file: None,
        cookie_secure: false,
        session_persistence: false,
        session_ttl: Duration::from_secs(3600),
        max_message_size_mib: 1,
        p2p: Default::default(),
        allowed_origins: "*".into(),
        lockout: crate::login_policy::defaults(),
        trusted_proxies: crate::login_policy::TrustedProxies::default(),
    }
}

async fn setup(config: &Config) -> (Backend, Router) {
    let backend = Backend::open_with_policy(
        &config.database_url,
        Some(Bootstrap {
            username: "admin".into(),
            password: PASSWORD.into(),
        }),
        config.session_ttl,
        config.session_persistence,
        config.lockout,
    )
    .await
    .unwrap();
    let router =
        http::router(backend.clone(), config).layer(axum::extract::connect_info::MockConnectInfo(
            "127.0.0.1:1234".parse::<std::net::SocketAddr>().unwrap(),
        ));
    (backend, router)
}

fn digest(password: &str) -> String {
    hex::encode(Sha3_512::digest(password.as_bytes()))
}

async fn body(response: Response) -> String {
    String::from_utf8(
        to_bytes(response.into_body(), 128 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

struct Client {
    router: Router,
    cookie: String,
    token: String,
    peer: std::net::SocketAddr,
    forwarded: axum::http::HeaderMap,
}

impl Client {
    fn new(router: Router) -> Self {
        Self {
            router,
            cookie: String::new(),
            token: String::new(),
            peer: "127.0.0.1:1234".parse().unwrap(),
            forwarded: axum::http::HeaderMap::new(),
        }
    }

    async fn send(
        &mut self,
        method: &str,
        path: &str,
        content_type: &str,
        data: String,
    ) -> Response {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::COOKIE, &self.cookie)
            .header(header::CONTENT_TYPE, content_type)
            .header("x-csrf-token", &self.token)
            .body(Body::from(data))
            .unwrap();
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(self.peer));
        request.headers_mut().extend(self.forwarded.clone());
        let response = self.router.clone().oneshot(request).await.unwrap();
        if let Some(cookie) = response.headers().get(header::SET_COOKIE) {
            self.cookie = cookie.to_str().unwrap().split(';').next().unwrap().into();
        }
        response
    }

    async fn login(&mut self, password: &str, expected: &'static str) {
        self.login_as("admin", password, expected).await;
    }

    async fn login_as(&mut self, username: &str, password: &str, expected: &'static str) {
        let response = self.send("GET", "/login", "", String::new()).await;
        assert_eq!(response.status(), StatusCode::OK);
        let html = body(response).await;
        self.token = html
            .split("name=\"_csrf\" value=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .into();
        let data = serde_urlencoded::to_string([
            ("username", username.to_owned()),
            ("password", digest(password)),
        ])
        .unwrap();
        let response = self
            .send("POST", "/login", "application/x-www-form-urlencoded", data)
            .await;
        assert_eq!(response.status(), StatusCode::FOUND);
        assert_eq!(response.headers()[header::LOCATION], expected);
        if expected == "/" {
            let response = self.send("GET", "/csrf-token", "", String::new()).await;
            assert_eq!(response.status(), StatusCode::OK);
            self.token = serde_json::from_str::<serde_json::Value>(&body(response).await).unwrap()
                ["token"]
                .as_str()
                .unwrap()
                .into();
        }
    }
}

#[tokio::test]
async fn registration_rejects_names_changed_by_login_trim() {
    let (backend, router) = setup(&config()).await;
    let mut admin = Client::new(router.clone());
    admin.login(PASSWORD, "/").await;
    for (username, canonical) in [
        ("\tleading_tab", "leading_tab"),
        ("trailing_tab\t", "trailing_tab"),
        ("\0leading_nul", "leading_nul"),
        ("trailing_nul\0", "trailing_nul"),
        ("\rleading_cr", "leading_cr"),
        ("trailing_cr\r", "trailing_cr"),
    ] {
        let response = admin
            .send(
                "POST",
                "/admin/register-user",
                "application/json",
                json!({"username": username, "password": digest("new-user"), "role": "USER"})
                    .to_string(),
            )
            .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{username:?}");
        assert_eq!(body(response).await, "User already exists or invalid user");
        // Rejection must leave no account behind, even under its exact input name.
        let response = admin
            .send(
                "DELETE",
                "/admin/delete-user",
                "application/json",
                json!({"username": username}).to_string(),
            )
            .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(body(response).await, "Invalid user or deletion failed");
        // The invalid input must not reserve or silently create its trimmed name.
        let response = admin
            .send(
                "POST",
                "/admin/register-user",
                "application/json",
                json!({"username": canonical, "password": digest("new-user"), "role": "USER"})
                    .to_string(),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let mut client = Client::new(router.clone());
        client.login_as(canonical, "new-user", "/").await;
    }
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn registered_canonical_names_can_login_with_exact_identity() {
    let (backend, router) = setup(&config()).await;
    let mut admin = Client::new(router.clone());
    admin.login(PASSWORD, "/").await;
    for username in [
        "plain",
        "\u{00a0}nonbreak\u{00a0}",
        "\u{2003}wide\u{2003}",
        "Жёлтый😀",
        "inner\tname",
    ] {
        let response = admin
            .send(
                "POST",
                "/admin/register-user",
                "application/json",
                json!({"username": username, "password": digest("new-user"), "role": "USER"})
                    .to_string(),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK, "{username:?}");
        let mut client = Client::new(router.clone());
        client.login_as(username, "new-user", "/").await;
        let response = client.send("GET", "/whoami", "", String::new()).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body(response).await).unwrap(),
            json!({"username": username, "role": "USER"}),
        );
    }
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn cookieless_liveness_and_assets_do_not_allocate_sessions() {
    let (backend, router) = setup(&config()).await;
    for path in [
        "/health",
        "/ping",
        "/assets/js/login.js",
        "/assets/js/sha3.min.js",
    ] {
        let response = router
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            !response.headers().contains_key(header::SET_COOKIE),
            "{path}"
        );
    }
    let response = router
        .oneshot(
            Request::builder()
                .uri("/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(response.headers().contains_key(header::SET_COOKIE));
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn router_applies_secure_cookie_and_configured_size() {
    let mut settings = config();
    settings.cookie_secure = true;
    settings.max_message_size_mib = 7;
    let (backend, router) = setup(&settings).await;
    let mut client = Client::new(router);
    let response = client.send("GET", "/login", "", String::new()).await;
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    for attribute in ["HttpOnly", "Secure", "SameSite=Lax", "Path=/"] {
        assert!(cookie.contains(attribute), "missing {attribute}");
    }
    let parsed = Cookie::parse(cookie).unwrap();
    assert_eq!(parsed.max_age(), None);
    assert_eq!(parsed.expires(), None);
    client.login(PASSWORD, "/").await;
    let response = client.send("GET", "/max-size", "", String::new()).await;
    let parsed = Cookie::parse(response.headers()[header::SET_COOKIE].to_str().unwrap()).unwrap();
    assert_eq!(parsed.max_age(), None);
    assert_eq!(parsed.expires(), None);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body(response).await).unwrap(),
        json!({"maxsize": 7 * 1_048_576})
    );
    let response = client
        .send("GET", "/max-message-size", "", String::new())
        .await;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body(response).await).unwrap(),
        json!({"maxmessagesize": 7})
    );
    let response = client.send("POST", "/logout", "", String::new()).await;
    assert_eq!(response.status(), StatusCode::FOUND);
    let removed = Cookie::parse(response.headers()[header::SET_COOKIE].to_str().unwrap()).unwrap();
    assert_eq!(removed.value(), "");
    assert_eq!(removed.max_age(), Some(time::Duration::ZERO));
    assert!(removed.expires_datetime().unwrap() < time::OffsetDateTime::now_utc());
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn invalid_header_takes_precedence_over_valid_form_csrf() {
    let (backend, router) = setup(&config()).await;
    let mut client = Client::new(router);
    client.login(PASSWORD, "/").await;
    let data = serde_urlencoded::to_string([("_csrf", client.token.clone())]).unwrap();
    client.token = "invalid".into();
    let response = client
        .send("POST", "/logout", "application/x-www-form-urlencoded", data)
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = client
        .send("GET", "/validate-session", "", String::new())
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, "OK");
    backend.shutdown().await.unwrap();
}

#[derive(Clone, Copy)]
enum Revoke {
    Logout,
    Password,
}

async fn stale_body_cannot_mutate_after_revoke(revoke: Revoke) {
    let (backend, router) = setup(&config()).await;
    let mut original = Client::new(router.clone());
    original.login(PASSWORD, "/").await;
    let original_cookie = original.cookie.clone();
    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let stream =
        tokio_stream::once((entered_tx, release_rx)).then(|(entered_tx, release_rx)| async move {
            // JSON collection is after the real auth/CSRF layers. Signal the exact
            // boundary, then keep the request's cached principal pending across revoke.
            entered_tx.send(()).unwrap();
            release_rx.await.unwrap();
            Ok::<_, Infallible>(Bytes::from(
                json!({"newPassword": digest("stale-overwrite")}).to_string(),
            ))
        });
    let request = Request::builder()
        .method("PUT")
        .uri("/update-password")
        .header(header::COOKIE, &original.cookie)
        .header("x-csrf-token", &original.token)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from_stream(stream))
        .unwrap();
    let pending = tokio::spawn(router.clone().oneshot(request));
    tokio::time::timeout(Duration::from_secs(5), entered_rx)
        .await
        .unwrap()
        .unwrap();
    let surviving_password = match revoke {
        Revoke::Logout => {
            let response = original.send("POST", "/logout", "", String::new()).await;
            assert_eq!(response.status(), StatusCode::FOUND);
            PASSWORD
        }
        Revoke::Password => {
            let mut sibling = Client::new(router.clone());
            sibling.login(PASSWORD, "/").await;
            let response = sibling
                .send(
                    "PUT",
                    "/update-password",
                    "application/json",
                    json!({"newPassword": digest("committed-replacement")}).to_string(),
                )
                .await;
            assert_eq!(response.status(), StatusCode::OK);
            "committed-replacement"
        }
    };
    release_tx.send(()).unwrap();
    let response = tokio::time::timeout(Duration::from_secs(5), pending)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(response.status(), StatusCode::FOUND);
    assert_eq!(response.headers()[header::LOCATION], "/login");
    // tower-sessions may save the stale request's snapshot after the flush. The
    // application's Core gate must still make that cookie unusable.
    let replay = Request::builder()
        .uri("/whoami")
        .header(header::COOKIE, original_cookie)
        .body(Body::empty())
        .unwrap();
    let response = router.clone().oneshot(replay).await.unwrap();
    assert_eq!(response.status(), StatusCode::FOUND);
    let mut fresh = Client::new(router);
    fresh.login("stale-overwrite", "/login?error").await;
    fresh.login(surviving_password, "/").await;
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn logout_wins_against_request_whose_body_arrives_late() {
    stale_body_cannot_mutate_after_revoke(Revoke::Logout).await;
}

#[tokio::test]
async fn password_change_wins_against_request_whose_body_arrives_late() {
    stale_body_cannot_mutate_after_revoke(Revoke::Password).await;
}

async fn hold_login_body(
    router: Router,
    cookie: &str,
    token: &str,
) -> (tokio::task::JoinHandle<Response>, oneshot::Sender<()>) {
    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let data = serde_urlencoded::to_string([
        ("username", "admin".to_owned()),
        ("password", digest(PASSWORD)),
    ])
    .unwrap();
    let stream = tokio_stream::once((entered_tx, release_rx, data)).then(
        |(entered_tx, release_rx, data)| async move {
            // With the CSRF header present, Form reads after auth/CSRF middleware.
            // Both requests retain the original principal and session snapshot.
            entered_tx.send(()).unwrap();
            release_rx.await.unwrap();
            Ok::<_, Infallible>(Bytes::from(data))
        },
    );
    let request = Request::builder()
        .method("POST")
        .uri("/login")
        .header(header::COOKIE, cookie)
        .header("x-csrf-token", token)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from_stream(stream))
        .unwrap();
    let pending = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
    tokio::time::timeout(Duration::from_secs(5), entered_rx)
        .await
        .unwrap()
        .unwrap();
    (pending, release_tx)
}

async fn completed_login_cookie(pending: tokio::task::JoinHandle<Response>) -> String {
    let response = tokio::time::timeout(Duration::from_secs(5), pending)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response.status(), StatusCode::FOUND);
    assert_eq!(response.headers()[header::LOCATION], "/");
    response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn concurrent_logins_revoke_original_and_logout_remains_per_login() {
    let (backend, router) = setup(&config()).await;
    let mut original = Client::new(router.clone());
    original.login(PASSWORD, "/").await;
    let old = original.cookie.clone();
    let (first, release_first) = hold_login_body(router.clone(), &old, &original.token).await;
    let (second, release_second) = hold_login_body(router.clone(), &old, &original.token).await;
    release_first.send(()).unwrap();
    let first_cookie = completed_login_cookie(first).await;
    release_second.send(()).unwrap();
    let second_cookie = completed_login_cookie(second).await;
    assert_ne!(first_cookie, old);
    assert_ne!(second_cookie, old);
    assert_ne!(first_cookie, second_cookie);
    assert_eq!(
        original
            .send("GET", "/whoami", "", String::new())
            .await
            .status(),
        StatusCode::FOUND
    );
    let mut first = Client {
        router: router.clone(),
        cookie: first_cookie.clone(),
        token: String::new(),
        peer: "127.0.0.1:1234".parse().unwrap(),
        forwarded: axum::http::HeaderMap::new(),
    };
    let token_response = first.send("GET", "/csrf-token", "", String::new()).await;
    assert_eq!(token_response.status(), StatusCode::OK);
    first.token =
        serde_json::from_str::<serde_json::Value>(&body(token_response).await).unwrap()["token"]
            .as_str()
            .unwrap()
            .into();
    assert_eq!(
        first
            .send("POST", "/logout", "", String::new())
            .await
            .status(),
        StatusCode::FOUND
    );
    let mut second = Client {
        router,
        cookie: second_cookie.clone(),
        token: String::new(),
        peer: "127.0.0.1:1234".parse().unwrap(),
        forwarded: axum::http::HeaderMap::new(),
    };
    assert_eq!(
        second
            .send("GET", "/whoami", "", String::new())
            .await
            .status(),
        StatusCode::OK
    );
    first.cookie = first_cookie;
    assert_eq!(
        first
            .send("GET", "/whoami", "", String::new())
            .await
            .status(),
        StatusCode::FOUND
    );
    let token_response = second.send("GET", "/csrf-token", "", String::new()).await;
    second.token = serde_json::from_str::<serde_json::Value>(&body(token_response).await).unwrap()
        ["token"]
        .as_str()
        .unwrap()
        .into();
    assert_eq!(
        second
            .send(
                "PUT",
                "/update-password",
                "application/json",
                json!({"newPassword": digest("replacement")}).to_string()
            )
            .await
            .status(),
        StatusCode::OK
    );
    second.cookie = second_cookie;
    assert_eq!(
        second
            .send("GET", "/whoami", "", String::new())
            .await
            .status(),
        StatusCode::FOUND
    );
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn fresh_login_after_logout_does_not_restore_old_cookie() {
    let (backend, router) = setup(&config()).await;
    let mut original = Client::new(router.clone());
    original.login(PASSWORD, "/").await;
    let old_cookie = original.cookie.clone();
    let (pending, release) = hold_login_body(router.clone(), &old_cookie, &original.token).await;
    assert_eq!(
        original
            .send("POST", "/logout", "", String::new())
            .await
            .status(),
        StatusCode::FOUND
    );
    release.send(()).unwrap();
    let fresh_cookie = completed_login_cookie(pending).await;
    assert_ne!(old_cookie, fresh_cookie);
    original.cookie = old_cookie;
    assert_eq!(
        original
            .send("GET", "/whoami", "", String::new())
            .await
            .status(),
        StatusCode::FOUND
    );
    original.cookie = fresh_cookie;
    assert_eq!(
        original
            .send("GET", "/whoami", "", String::new())
            .await
            .status(),
        StatusCode::OK
    );
    backend.shutdown().await.unwrap();
}

#[path = "durable_http_tests.rs"]
mod durable;

#[path = "http_lockout_tests.rs"]
mod lockout;
