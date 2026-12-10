mod auth;
mod ccb1;
mod config;
mod delivery;
mod http;
#[cfg(test)]
mod http_tests;
mod legacy;
mod login_policy;
mod p2p_network;
mod sessions;
mod stomp;
mod websocket;

use std::{future::IntoFuture, process::ExitCode, time::Duration};

use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use tokio::sync::watch;

const HTTP_DRAIN_TIMEOUT: Duration = Duration::from_secs(10);

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Server startup or shutdown failed: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = config::Config::from_env()?;
    // Bind before touching bootstrap credentials or creating/migrating the DB.
    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    let bootstrap = config.bootstrap().await?;
    let backend = auth::Backend::open_with_lifecycle(
        &config.database_url,
        bootstrap,
        config.session_ttl,
        config.session_persistence,
        config.lockout,
        config.lifecycle,
    )
    .await?;
    let (grace_tx, grace_rx) = watch::channel(false);
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let app = http::router(backend.clone(), &config)
        .layer(middleware::from_fn_with_state(cancel_rx, cancel_request));
    eprintln!(
        "ClipCascade HTTP listening on {} ({})",
        listener.local_addr()?,
        match (config.p2p.enabled, config.session_persistence) {
            (true, true) => "p2p-durable-sessions",
            (true, false) => "p2p-memory-sessions",
            (false, true) => "p2s-durable-sessions",
            (false, false) => "p2s-memory-sessions",
        }
    );
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(wait_for_shutdown(grace_rx))
    .into_future();
    tokio::pin!(server);
    let result = tokio::select! {
        result = &mut server => result,
        signal = shutdown_signal() => {
            signal?;
            grace_tx.send_replace(true);
            // Seal upgrade registration and cancel all socket readers/writers
            // before draining HTTP. In-flight handshakes cannot reopen a socket.
            backend.close_sockets().await?;
            match tokio::time::timeout(HTTP_DRAIN_TIMEOUT, &mut server).await {
                Ok(result) => result,
                Err(_) => {
                    eprintln!("HTTP drain deadline reached; cancelling in-flight requests");
                    cancel_tx.send_replace(true);
                    server.await
                }
            }
        }
    };
    // Cancellation drops request futures, not commands already admitted to the
    // account owner. The FIFO stop command follows and finishes those mutations.
    backend.shutdown().await?;
    result?;
    Ok(())
}

async fn wait_for_shutdown(mut signal: watch::Receiver<bool>) {
    if !*signal.borrow() {
        let _ = signal.changed().await;
    }
}

async fn cancel_request(
    State(signal): State<watch::Receiver<bool>>,
    request: Request,
    next: Next,
) -> Response {
    tokio::select! {
        biased;
        () = wait_for_shutdown(signal) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        response = next.run(request) => response,
    }
}

async fn shutdown_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    let terminate = async {
        let mut signal = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        signal.recv().await;
        Ok(())
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<std::io::Result<()>>();
    tokio::select! {
        result = tokio::signal::ctrl_c() => result,
        result = terminate => result,
    }
}
