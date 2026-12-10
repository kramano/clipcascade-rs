//! Wire adaptation only. Account mutations recheck their principal in the auth actor.
use axum::{
    Form, Json, Router,
    body::{Body, to_bytes},
    extract::{
        DefaultBodyLimit, Query, Request, State, rejection::JsonRejection, ws::WebSocketUpgrade,
    },
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post, put},
};
use axum_login::AuthManagerLayerBuilder;
use axum_tower_sessions_csrf::{CsrfMiddleware, TOKEN_HEADER, TOKEN_KEY, get_or_create_token};
use serde::Deserialize;
use serde_json::json;
use tower_sessions::{Expiry, Session, SessionManagerLayer, cookie::Cookie};

use crate::{
    auth::{
        AccountChange, Backend, Credentials, LogoutResult, LogoutScope, Mutation,
        trim_login_username,
    },
    config::Config,
};

type AuthSession = axum_login::AuthSession<Backend>;
const BODY_LIMIT: usize = 64 * 1024;

#[derive(Clone)]
struct Settings {
    max_mib: u32,
    trusted_proxies: crate::login_policy::TrustedProxies,
    allowed_origins: String,
    p2p: crate::p2p_network::Settings,
}

pub fn router(backend: Backend, config: &Config) -> Router {
    let sessions = SessionManagerLayer::new(backend.sessions.clone())
        .with_name("JSESSIONID")
        .with_http_only(true)
        .with_same_site(tower_sessions::cookie::SameSite::Lax)
        .with_secure(config.cookie_secure)
        .with_expiry(Expiry::OnInactivity(time::Duration::seconds(
            config.session_ttl.as_secs() as i64,
        )))
        .with_always_save(true);
    Router::new()
        .route("/health", get(|| async { "OK" }))
        .route("/ping", get(|| async { "pong" }))
        .route("/login", get(login_page).post(login))
        .route("/logout", get(logout_page).post(logout))
        .route("/assets/js/sha3.min.js", get(sha3_asset))
        .route("/assets/js/login.js", get(login_asset))
        .route("/", get(home))
        .route("/whoami", get(whoami))
        .route("/validate-session", get(|| async { "OK" }))
        .route(
            "/server-mode",
            get(|State(s): State<Settings>| async move {
                Json(json!({"mode": if s.p2p.enabled { "P2P" } else { "P2S" }}))
            }),
        )
        .route(
            "/stun-url",
            get(|State(s): State<Settings>| async move {
                Json(json!({"url": if s.p2p.enabled { s.p2p.stun_url } else { String::new() }}))
            }),
        )
        .route("/max-size", get(max_size))
        .route("/max-message-size", get(max_message_size))
        .route("/csrf-token", get(csrf_token))
        .route("/clipsocket", get(clipsocket))
        .route("/p2psignaling", get(p2psignaling))
        .route("/clipbinary/recipients", get(recipients))
        .route("/logout-session", delete(logout_sessions))
        .route("/admin/logout-user-session", delete(logout_user_sessions))
        .route("/admin/logout-all-sessions", delete(logout_all_sessions))
        .route("/admin/register-user", post(register_user))
        .route("/admin/delete-user", delete(delete_user))
        .route("/admin/toggle-user-status", put(toggle_user_status))
        .route("/admin/update-username", put(update_username))
        .route("/admin/unlock-user", put(unlock_user))
        .route("/update-password", put(update_password))
        .route("/admin/update-user-password", put(admin_update_password))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn(require_login))
        .layer(middleware::from_fn(csrf_check))
        .layer(middleware::from_fn(form_csrf_header))
        .layer(middleware::from_fn(expired_session))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(AuthManagerLayerBuilder::new(backend, sessions).build())
        .layer(middleware::from_fn(response_headers))
        .with_state(Settings {
            max_mib: config.max_message_size_mib,
            trusted_proxies: config.trusted_proxies.clone(),
            allowed_origins: config.allowed_origins.clone(),
            p2p: config.p2p.clone(),
        })
}

async fn recipients(auth: AuthSession) -> Response {
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    match auth.backend().recipients(user.login_id).await {
        Ok(Some(snapshot)) => Json(snapshot).into_response(),
        Ok(None) => redirect("/login"),
        Err(_) => internal_error(),
    }
}

async fn p2psignaling(
    auth: AuthSession,
    State(settings): State<Settings>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !settings.p2p.enabled {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !crate::websocket::origin_allowed(&headers, &settings.allowed_origins) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    let backend = auth.backend().clone();
    // Final registration and both endpoint write checks share the auth owner.
    let socket = match backend.open_p2p(user.login_id, settings.p2p).await {
        Ok(socket) => socket,
        Err(_) => return internal_error(),
    };
    let limit = (u64::from(settings.max_mib) * 2 * 1024 * 1024)
        .min(crate::websocket::MAX_FRAME_BYTES as u64) as usize;
    ws.read_buffer_size(16 * 1024)
        .write_buffer_size(0)
        .max_message_size(limit)
        .max_frame_size(limit)
        .max_write_buffer_size(limit + 64 * 1024)
        .on_upgrade(move |transport| crate::p2p_network::serve(transport, backend, socket))
}

async fn clipsocket(
    auth: AuthSession,
    State(settings): State<Settings>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if settings.p2p.enabled {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !crate::websocket::origin_allowed(&headers, &settings.allowed_origins) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    let backend = auth.backend().clone();
    // Registration is serialized with revocation before handing ownership to
    // Axum. A failed/cancelled upgrade drops the RAII socket registration.
    let socket = match backend.open_socket(user.login_id).await {
        Ok(Some(socket)) => socket,
        Ok(None) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return internal_error(),
    };
    let limit = (u64::from(settings.max_mib) * 2 * 1024 * 1024)
        .min(crate::websocket::MAX_FRAME_BYTES as u64) as usize;
    ws.protocols(["v12.stomp", "v11.stomp", "v10.stomp"])
        .read_buffer_size(16 * 1024)
        .write_buffer_size(0)
        .max_message_size(limit)
        .max_frame_size(limit)
        .max_write_buffer_size(limit + 64 * 1024)
        .on_upgrade(move |transport| crate::websocket::serve(transport, backend, socket, limit))
}

fn redirect(location: &'static str) -> Response {
    (StatusCode::FOUND, [(header::LOCATION, location)]).into_response()
}

fn internal_error() -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, "Internal server error").into_response()
}

async fn response_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    // Java's JSESSIONID is a browser-session cookie. Keep the store's inactivity
    // TTL, while removing persistent browser expiry from live cookies only.
    // A logout removal cookie must retain its Max-Age/Expires attributes.
    if let header::Entry::Occupied(mut cookies) = headers.entry(header::SET_COOKIE) {
        for value in cookies.iter_mut() {
            let Ok(raw) = value.to_str() else {
                continue;
            };
            let Ok(mut cookie) = Cookie::parse(raw) else {
                continue;
            };
            if cookie.name() == "JSESSIONID" && !cookie.value().is_empty() {
                cookie.set_max_age(None);
                cookie.unset_expires();
                if let Ok(adapted) = HeaderValue::from_str(&cookie.to_string()) {
                    *value = adapted;
                }
            }
        }
    }
    response
}

async fn require_login(auth: AuthSession, request: Request, next: Next) -> Response {
    if matches!(
        request.uri().path(),
        "/login"
            | "/logout"
            | "/health"
            | "/ping"
            | "/assets/js/sha3.min.js"
            | "/assets/js/login.js"
    ) || auth.user().await.is_some()
    {
        next.run(request).await
    } else {
        redirect("/login")
    }
}

async fn expired_session(
    auth: AuthSession,
    session: Session,
    request: Request,
    next: Next,
) -> Response {
    match session.get::<bool>("clipcascade.authenticated").await {
        Ok(Some(true)) if auth.user().await.is_none() => {
            if session.flush().await.is_err() {
                return internal_error();
            }
            redirect("/login?expired")
        }
        Err(_) => internal_error(),
        _ => next.run(request).await,
    }
}

async fn csrf_check(auth: AuthSession, session: Session, request: Request, next: Next) -> Response {
    // Token-bearing pages create lazily. Polling liveness and reading assets must
    // not allocate a fresh anonymous session for each cookieless request.
    if matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return next.run(request).await;
    }
    let anonymous = auth.user().await.is_none();
    let response = CsrfMiddleware::middleware(session, request, next).await;
    // Spring's anonymous CSRF failure passes through its authenticated error route.
    if anonymous && response.status() == StatusCode::FORBIDDEN {
        redirect("/login")
    } else {
        response
    }
}

// Keep the library's token generation, storage and validation. Spring accepts both
// a header and an URL-encoded form parameter; its header takes precedence.
async fn form_csrf_header(mut request: Request, next: Next) -> Response {
    if matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::DELETE | Method::PATCH
    ) && !request.headers().contains_key(TOKEN_HEADER)
        && request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                v.split(';').next().is_some_and(|v| {
                    v.trim()
                        .eq_ignore_ascii_case("application/x-www-form-urlencoded")
                })
            })
    {
        let (mut parts, body) = request.into_parts();
        let bytes = match to_bytes(body, BODY_LIMIT).await {
            Ok(bytes) => bytes,
            Err(_) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        };
        if let Ok(fields) = serde_urlencoded::from_bytes::<Vec<(String, String)>>(&bytes)
            && let Some((_, token)) = fields.iter().find(|(key, _)| key == "_csrf")
            && let Ok(value) = HeaderValue::from_str(token)
        {
            parts.headers.insert(TOKEN_HEADER, value);
        }
        request = Request::from_parts(parts, Body::from(bytes));
    }
    next.run(request).await
}

async fn login_page(
    session: Session,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let token = match get_or_create_token(&session).await {
        Ok(token) => token,
        Err(_) => return internal_error(),
    };
    let message = if query.contains_key("error") {
        "Bad credentials"
    } else if query.contains_key("logout") {
        "You have been signed out"
    } else {
        ""
    };
    // Token is generated by the library as hexadecimal, never reflected request text.
    Html(format!(r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>ClipCascade - Log in</title><script src="/assets/js/sha3.min.js" defer></script><script src="/assets/js/login.js" defer></script></head><body><main><h1>ClipCascade</h1><p>{message}</p><form id="login" method="post" action="/login"><label>Username <input name="username" autocomplete="username" required></label><label>Password <input type="password" id="password" autocomplete="current-password" required></label><input type="hidden" name="password" id="digest"><input type="hidden" name="_csrf" value="{token}"><button type="submit">Log in</button><noscript>Enable JavaScript to log in.</noscript></form></main></body></html>"#)).into_response()
}

async fn login(
    peer: axum::extract::ConnectInfo<std::net::SocketAddr>,
    State(settings): State<Settings>,
    headers: HeaderMap,
    auth: AuthSession,
    session: Session,
    Form(fields): Form<Vec<(String, String)>>,
) -> Response {
    let Some(client_ip) = settings.trusted_proxies.resolve(peer.0.ip(), &headers) else {
        return redirect("/login?error");
    };
    // Spring's authentication filter uses the first parameter, defaults missing
    // credentials to empty strings, and applies Java String.trim to the username.
    // Rust trim would additionally remove Unicode whitespace that Java preserves.
    let field = |name| {
        fields
            .iter()
            .find(|(key, _)| key == name)
            .map_or("", |(_, value)| value.as_str())
    };
    let user = match auth
        .authenticate(Credentials {
            client_ip,
            username: trim_login_username(field("username")).into(),
            password: field("password").into(),
        })
        .await
    {
        Ok(Some(user)) => user,
        Ok(None) => return redirect("/login?error"),
        Err(_) => return internal_error(),
    };
    if let Some(previous) = auth.user().await
        && auth
            .backend()
            .revoke_login(previous.login_id)
            .await
            .is_err()
    {
        let _ = auth.backend().revoke_login(user.login_id).await;
        return internal_error();
    }
    // Always cycle, including a login from an expired or already authenticated session.
    // axum-login also cycles the first anonymous login as its own fixation protection.
    if session.cycle_id().await.is_err()
        || auth.login(&user).await.is_err()
        || session.remove::<String>(TOKEN_KEY).await.is_err()
        || session
            .insert("clipcascade.authenticated", true)
            .await
            .is_err()
    {
        let _ = auth.backend().revoke_login(user.login_id).await;
        let _ = auth.logout().await;
        return internal_error();
    }
    redirect("/")
}

async fn logout(auth: AuthSession) -> Response {
    if let Some(user) = auth.user().await
        && auth.backend().revoke_login(user.login_id).await.is_err()
    {
        return internal_error();
    }
    if auth.logout().await.is_err() {
        return internal_error();
    }
    redirect("/login?logout")
}

async fn logout_page(session: Session) -> Response {
    let token = match get_or_create_token(&session).await {
        Ok(token) => token,
        Err(_) => return internal_error(),
    };
    Html(format!(r#"<!doctype html><html lang="en"><title>ClipCascade - Log out</title><form method="post" action="/logout"><input type="hidden" name="_csrf" value="{token}"><button>Log out</button></form></html>"#)).into_response()
}

async fn home() -> Html<&'static str> {
    Html(
        "<!doctype html><html lang=\"en\"><title>ClipCascade</title><h1>ClipCascade</h1><p>You are signed in.</p><a href=\"/logout\">Log out</a></html>",
    )
}

async fn sha3_asset() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../assets/sha3.min.js"),
    )
}

async fn login_asset() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../assets/login.js"),
    )
}

async fn whoami(auth: AuthSession) -> Response {
    match auth.user().await {
        Some(user) => {
            Json(json!({"username": user.username, "role": user.role.as_str()})).into_response()
        }
        None => redirect("/login"),
    }
}

async fn csrf_token(session: Session) -> Response {
    match get_or_create_token(&session).await {
        Ok(token) => {
            Json(json!({"token":token,"headerName":"X-CSRF-TOKEN","parameterName":"_csrf"}))
                .into_response()
        }
        Err(_) => internal_error(),
    }
}

async fn max_size(State(settings): State<Settings>) -> Json<serde_json::Value> {
    Json(json!({"maxsize": u64::from(settings.max_mib) * 1024 * 1024}))
}

async fn max_message_size(State(settings): State<Settings>) -> Json<serde_json::Value> {
    Json(json!({"maxmessagesize": settings.max_mib}))
}

#[derive(Deserialize)]
struct RegisterUser {
    username: String,
    password: String,
    role: String,
    #[serde(default = "enabled")]
    enabled: bool,
}
fn enabled() -> bool {
    true
}

#[derive(Deserialize)]
struct Username {
    username: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PasswordUpdate {
    new_password: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AdminPasswordUpdate {
    username: Option<String>,
    new_password: Option<String>,
}

fn mutation_response(
    result: Result<Mutation, crate::auth::Error>,
    success: &'static str,
    invalid: &'static str,
) -> Response {
    match result {
        Ok(Mutation::Applied) => (StatusCode::OK, success).into_response(),
        Ok(Mutation::Unauthorized) => redirect("/login"),
        Ok(Mutation::Forbidden) => (StatusCode::BAD_REQUEST, "Forbidden").into_response(),
        Ok(Mutation::RoleMustBeUser) => {
            (StatusCode::BAD_REQUEST, "Role must be user").into_response()
        }
        Ok(Mutation::AdminCannotBeDeleted) => {
            (StatusCode::BAD_REQUEST, "admin user cannot be deleted").into_response()
        }
        Ok(Mutation::Invalid) => (StatusCode::BAD_REQUEST, invalid).into_response(),
        Err(_) => internal_error(),
    }
}

async fn register_user(
    peer: axum::extract::ConnectInfo<std::net::SocketAddr>,
    State(settings): State<Settings>,
    headers: HeaderMap,
    auth: AuthSession,
    payload: Result<Json<RegisterUser>, JsonRejection>,
) -> Response {
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    let Ok(Json(payload)) = payload else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    mutation_response(
        auth.backend()
            .create_user_from(
                user.login_id,
                crate::auth::Registration {
                    username: payload.username,
                    password: payload.password,
                    role: payload.role,
                    enabled: payload.enabled,
                },
                settings.trusted_proxies.resolve(peer.0.ip(), &headers),
            )
            .await,
        "User registered successfully",
        "User already exists or invalid user",
    )
}

async fn delete_user(
    auth: AuthSession,
    payload: Result<Json<Username>, JsonRejection>,
) -> Response {
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    let Ok(Json(payload)) = payload else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    mutation_response(
        auth.backend()
            .delete_user(user.login_id, payload.username.unwrap_or_default())
            .await,
        "User deleted successfully",
        "Invalid user or deletion failed",
    )
}

async fn update_password(
    auth: AuthSession,
    payload: Result<Json<PasswordUpdate>, JsonRejection>,
) -> Response {
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    let Ok(Json(payload)) = payload else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    mutation_response(
        auth.backend()
            .change_password(
                user.login_id,
                None,
                payload.new_password.unwrap_or_default(),
            )
            .await,
        "Password updated successfully",
        "Invalid user or password",
    )
}

async fn admin_update_password(
    auth: AuthSession,
    payload: Result<Json<AdminPasswordUpdate>, JsonRejection>,
) -> Response {
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    let Ok(Json(payload)) = payload else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    mutation_response(
        auth.backend()
            .change_password(
                user.login_id,
                Some(payload.username.unwrap_or_default()),
                payload.new_password.unwrap_or_default(),
            )
            .await,
        "Password updated successfully",
        "Invalid user or password",
    )
}

async fn logout_scope(auth: AuthSession, scope: LogoutScope) -> Response {
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    match auth.backend().logout_sessions(user.login_id, scope).await {
        Ok(LogoutResult::LoggedOut(message)) => (StatusCode::OK, message).into_response(),
        Ok(LogoutResult::Unauthorized) => redirect("/login"),
        Ok(LogoutResult::Forbidden) => (StatusCode::FORBIDDEN, "Forbidden").into_response(),
        Ok(LogoutResult::InvalidUsername) => {
            (StatusCode::BAD_REQUEST, "Invalid username").into_response()
        }
        Ok(LogoutResult::NotFound) => (StatusCode::BAD_REQUEST, "User not found").into_response(),
        Err(_) => internal_error(),
    }
}

async fn logout_sessions(auth: AuthSession) -> Response {
    logout_scope(auth, LogoutScope::CurrentUser).await
}

async fn logout_all_sessions(auth: AuthSession) -> Response {
    logout_scope(auth, LogoutScope::All).await
}

async fn logout_user_sessions(
    auth: AuthSession,
    payload: Result<Json<AccountFields>, JsonRejection>,
) -> Response {
    let Ok(Json(mut payload)) = payload else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    logout_scope(
        auth,
        LogoutScope::User(take_field(&mut payload, "username")),
    )
    .await
}

// These Java endpoints deserialize Map<String, String>: JSON scalar values are
// coerced to strings, null/missing remain absent, and containers are rejected.
fn scalar_string<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(value) => Ok(Some(value)),
        serde_json::Value::Bool(value) => Ok(Some(value.to_string())),
        serde_json::Value::Number(value) => Ok(Some(value.to_string())),
        _ => Err(serde::de::Error::custom("expected a scalar string")),
    }
}

#[derive(Deserialize)]
#[serde(transparent)]
struct ScalarField(#[serde(deserialize_with = "scalar_string")] Option<String>);

type AccountFields = std::collections::HashMap<String, ScalarField>;

fn take_field(fields: &mut AccountFields, name: &str) -> String {
    fields
        .remove(name)
        .and_then(|field| field.0)
        .unwrap_or_default()
}

async fn toggle_user_status(
    auth: AuthSession,
    payload: Result<Json<AccountFields>, JsonRejection>,
) -> Response {
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    let Ok(Json(mut payload)) = payload else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    // Boolean.parseBoolean returns false for absent/null/other scalar strings.
    let enabled = take_field(&mut payload, "enabled").eq_ignore_ascii_case("true");
    mutation_response(
        auth.backend()
            .change_account(
                user.login_id,
                take_field(&mut payload, "username"),
                AccountChange::Enabled(enabled),
            )
            .await,
        if enabled {
            "User enabled successfully"
        } else {
            "User disabled successfully"
        },
        "Invalid user or operation failed",
    )
}

async fn update_username(
    auth: AuthSession,
    payload: Result<Json<AccountFields>, JsonRejection>,
) -> Response {
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    let Ok(Json(mut payload)) = payload else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    mutation_response(
        auth.backend()
            .change_account(
                user.login_id,
                take_field(&mut payload, "oldUsername"),
                AccountChange::Rename(take_field(&mut payload, "newUsername")),
            )
            .await,
        "Username updated successfully",
        "Invalid user or username",
    )
}

async fn unlock_user(
    auth: AuthSession,
    payload: Result<Json<AccountFields>, JsonRejection>,
) -> Response {
    let Some(user) = auth.user().await else {
        return redirect("/login");
    };
    let Ok(Json(mut payload)) = payload else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    mutation_response(
        auth.backend()
            .unlock_user(user.login_id, take_field(&mut payload, "username"))
            .await,
        "User unlocked successfully",
        "Invalid user or operation failed",
    )
}
