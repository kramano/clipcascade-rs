//! Real middleware composition for malformed persisted state and storage errors.
use super::*;
use sqlx::SqlitePool;
use tower_sessions::{SessionStore, session::Id};

#[tokio::test]
async fn invalid_durable_records_redirect_and_database_failure_denies_access() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config();
    config.database_url = format!("sqlite://{}", dir.path().join("db").display());
    config.session_persistence = true;
    let (backend, router) = setup(&config).await;
    let pool = SqlitePool::connect(&config.database_url).await.unwrap();
    let mut client = Client::new(router);
    for kind in 0..5 {
        client.login(PASSWORD, "/").await;
        let id: Id = client
            .cookie
            .strip_prefix("JSESSIONID=")
            .unwrap()
            .parse()
            .unwrap();
        match kind {
            0 => {
                backend.sessions.delete(&id).await.unwrap();
            }
            1 => {
                sqlx::query("UPDATE tower_sessions SET data=x'00' WHERE id=?")
                    .bind(id.to_string())
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            _ => {
                let mut record = backend.sessions.load(&id).await.unwrap().unwrap();
                match kind {
                    2 => {
                        record
                            .data
                            .insert("axum-login.data".into(), json!({"user_id":0}));
                    }
                    3 => {
                        record.data.insert("csrf_token".into(), json!(false));
                    }
                    _ => {
                        record
                            .data
                            .insert("clipcascade.authenticated".into(), json!("true"));
                    }
                }
                backend.sessions.save(&record).await.unwrap();
            }
        }
        let response = client.send("GET", "/whoami", "", String::new()).await;
        assert_eq!(response.status(), StatusCode::FOUND, "kind {kind}");
        assert_eq!(response.headers()[header::LOCATION], "/login");
    }
    client.login(PASSWORD, "/").await;
    // A real storage error must not degrade to cached authorization.
    sqlx::query("DROP TABLE tower_sessions")
        .execute(&pool)
        .await
        .unwrap();
    let response = client.send("GET", "/whoami", "", String::new()).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    backend.shutdown().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn post_response_save_error_cannot_acknowledge_a_successful_http_response() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config();
    config.database_url = format!("sqlite://{}", dir.path().join("db").display());
    config.session_persistence = true;
    let (backend, router) = setup(&config).await;
    let pool = SqlitePool::connect(&config.database_url).await.unwrap();
    let mut client = Client::new(router);
    client.login(PASSWORD, "/").await;
    sqlx::query("CREATE TRIGGER reject_save BEFORE INSERT ON tower_sessions BEGIN SELECT RAISE(ABORT,'test save failure'); END")
        .execute(&pool).await.unwrap();
    // whoami itself succeeds; with_always_save runs after it and must replace
    // that response when the storage write fails.
    let response = client.send("GET", "/whoami", "", String::new()).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    backend.shutdown().await.unwrap();
    pool.close().await;
}
