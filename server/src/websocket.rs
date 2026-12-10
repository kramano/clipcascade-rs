//! Authenticated STOMP subset. The owner controls identity/routing and the
//! delivery writer controls the transport admission boundary.
use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

use axum::{
    extract::ws::{Message, Utf8Bytes, WebSocket},
    http::{HeaderMap, header},
};
use bytes::Bytes;
use clipcascade_rs::state::{Capabilities, DeliveryKind};
use futures_util::{Stream, StreamExt};
use tokio::{sync::watch, time::Instant};

use crate::{
    auth::Backend,
    ccb1,
    delivery::{self, Outbound, Socket, SocketHandle, TargetedPublication},
    legacy,
    stomp::{self, Decoder, Frame, Item, Version},
};

// Independent of the 64 KiB HTTP body limit. A normal 1 MiB installation has
// a 2 MiB wire limit (base64/envelope overhead), matching the reference profile.
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_MIN_MS: u64 = 20_000;

pub fn origin_allowed(headers: &HeaderMap, allowed: &str) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    allowed
        .split(',')
        .map(str::trim)
        .any(|candidate| candidate == "*" || candidate == origin)
}

pub async fn serve(transport: WebSocket, backend: Backend, socket: Socket, limit: usize) {
    let (sink, stream) = transport.split();
    let (handle, queue, closed) = socket.into_parts();
    let version = Arc::new(AtomicU8::new(12));
    let encoding_version = version.clone();
    let writer = delivery::run_writer(
        backend.clone(),
        handle.clone(),
        queue,
        closed.clone(),
        sink,
        move |outbound| encode_outbound(outbound, load_version(&encoding_version)),
    );
    tokio::pin!(writer);
    let reader = read(stream, &backend, &handle, closed, version, limit);
    tokio::pin!(reader);
    tokio::select! {
        biased;
        () = &mut writer => {},
        drain = &mut reader => {
            // DISCONNECT/ERROR can request one final control frame. The writer
            // still obeys its out-of-band revoke signal and write deadline.
            if drain { writer.await; }
        },
    }
    let _ = backend.disconnect_socket(&handle).await;
}

fn load_version(value: &AtomicU8) -> Version {
    match value.load(Ordering::Relaxed) {
        10 => Version::V10,
        11 => Version::V11,
        _ => Version::V12,
    }
}

fn encode_outbound(outbound: &Outbound, version: Version) -> Option<Message> {
    let bytes = match outbound {
        Outbound::Control(body) => body.clone(),
        Outbound::Clipboard {
            body,
            subscription,
            message_id,
            binary,
        } => {
            let message_id = message_id.to_string();
            stomp::encode(
                "MESSAGE",
                &[
                    ("destination", "/user/queue/cliptext"),
                    ("subscription", subscription),
                    ("message-id", &message_id),
                    (
                        "content-type",
                        if *binary {
                            "application/octet-stream"
                        } else {
                            "application/json"
                        },
                    ),
                ],
                body,
                version,
            )
            .ok()?
        }
    };
    if matches!(outbound, Outbound::Clipboard { binary: true, .. }) {
        Some(Message::Binary(bytes))
    } else {
        Some(Message::Text(Utf8Bytes::try_from(bytes).ok()?))
    }
}

async fn revoked(closed: &mut watch::Receiver<bool>) {
    if !*closed.borrow() {
        let _ = closed.changed().await;
    }
}

async fn read<S>(
    mut stream: S,
    backend: &Backend,
    handle: &SocketHandle,
    mut closed: watch::Receiver<bool>,
    encoding_version: Arc<AtomicU8>,
    limit: usize,
) -> bool
where
    S: Stream<Item = Result<Message, axum::Error>> + Unpin,
{
    let mut decoder = Decoder::new(limit);
    let mut connected = false;
    let mut version = Version::V12;
    let connect_deadline = Instant::now() + CONNECT_TIMEOUT;
    let mut heartbeat = None::<Duration>;
    let mut next_heartbeat = connect_deadline;
    loop {
        let message = tokio::select! {
            biased;
            () = revoked(&mut closed) => return false,
            () = tokio::time::sleep_until(connect_deadline), if !connected => return false,
            () = tokio::time::sleep_until(next_heartbeat), if connected && heartbeat.is_some() => {
                if !backend.queue_control(handle, Bytes::from_static(b"\n"), false).await.unwrap_or(false) {
                    return false;
                }
                next_heartbeat = Instant::now() + heartbeat.expect("enabled heartbeat");
                continue;
            },
            message = stream.next() => message,
        };
        let chunk = match message {
            Some(Ok(Message::Text(text))) => text.into(),
            Some(Ok(Message::Binary(bytes))) => bytes,
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return false,
        };
        let mut remaining = chunk.as_ref();
        while !remaining.is_empty() {
            let count = remaining.len().min(decoder.remaining_capacity());
            if count == 0 || decoder.push(&remaining[..count]).is_err() {
                return protocol_error(backend, handle, version).await;
            }
            remaining = &remaining[count..];
            loop {
                let frame = match decoder.decode_next() {
                    Ok(Some(Item::Heartbeat)) => continue,
                    Ok(Some(Item::Frame(frame))) => frame,
                    Ok(None) => break,
                    Err(_) => return protocol_error(backend, handle, version).await,
                };
                if !connected {
                    if !matches!(frame.command.as_str(), "CONNECT" | "STOMP")
                        || frame.header("destination").is_some()
                        || !frame.body.is_empty()
                    {
                        return protocol_error(backend, handle, version).await;
                    }
                    let Ok(selected) = stomp::negotiate(frame.header("accept-version")) else {
                        return control(
                            backend,
                            handle,
                            "ERROR",
                            &[
                                ("version", "1.0,1.1,1.2"),
                                ("message", "No supported STOMP version"),
                            ],
                            version,
                            true,
                        )
                        .await;
                    };
                    let Ok(receive_heartbeat) = heartbeat_request(frame.header("heart-beat"))
                    else {
                        return protocol_error(backend, handle, version).await;
                    };
                    version = selected;
                    decoder.set_version(version);
                    encoding_version.store(
                        match version {
                            Version::V10 => 10,
                            Version::V11 => 11,
                            Version::V12 => 12,
                        },
                        Ordering::Relaxed,
                    );
                    let admitted = backend
                        .connect_socket_with_capabilities(
                            handle,
                            frame.header("x-clipcascade-no-self-echo") == Some("true"),
                            legacy::receive_limit(frame.header("x-clipcascade-receive-limit")),
                            Capabilities {
                                binary: frame.header("x-clipcascade-binary") == Some("ccb1"),
                                recipient_updates: frame.header("x-clipcascade-recipient-updates")
                                    == Some("1"),
                            },
                        )
                        .await
                        .unwrap_or(false);
                    if !admitted {
                        return false;
                    }
                    connected = true;
                    let session = handle.session_id();
                    let headers = [
                        ("version", version.as_str()),
                        ("heart-beat", "20000,0"),
                        ("session", &session),
                    ];
                    if !control(backend, handle, "CONNECTED", &headers, version, false).await {
                        return false;
                    }
                    if version != Version::V10 && receive_heartbeat > 0 {
                        heartbeat = Some(Duration::from_millis(
                            receive_heartbeat.max(HEARTBEAT_MIN_MS),
                        ));
                        next_heartbeat = Instant::now() + heartbeat.unwrap();
                    }
                    continue;
                }
                match command(backend, handle, &frame, version).await {
                    Action::Continue => {}
                    Action::Drain => return true,
                    Action::Close => return false,
                    Action::Error => return protocol_error(backend, handle, version).await,
                }
            }
        }
    }
}

enum Action {
    Continue,
    Drain,
    Close,
    Error,
}

async fn command(
    backend: &Backend,
    handle: &SocketHandle,
    frame: &Frame,
    version: Version,
) -> Action {
    let destination = frame.header("destination");
    let success = match frame.command.as_str() {
        "SUBSCRIBE" => {
            if destination != Some("/user/queue/cliptext")
                || (version != Version::V10 && !frame.body.is_empty())
                || !matches!(frame.header("ack"), None | Some("auto"))
            {
                return Action::Error;
            }
            let id = frame
                .header("id")
                .or_else(|| (version == Version::V10).then_some("/user/queue/cliptext"));
            let Some(id) = id.filter(|id| valid_subscription(id, version)) else {
                return Action::Error;
            };
            backend
                .subscribe_socket(handle, id.to_owned())
                .await
                .unwrap_or(false)
        }
        "UNSUBSCRIBE" => {
            if !frame.body.is_empty() {
                return Action::Error;
            }
            let id = frame.header("id").or_else(|| {
                (version == Version::V10 && destination == Some("/user/queue/cliptext"))
                    .then_some("/user/queue/cliptext")
            });
            if destination.is_some()
                && !(version == Version::V10 && destination == Some("/user/queue/cliptext"))
            {
                return Action::Error;
            }
            let Some(id) = id.filter(|id| valid_subscription(id, version)) else {
                return Action::Error;
            };
            backend
                .unsubscribe_socket(handle, id.to_owned())
                .await
                .unwrap_or(false)
        }
        "SEND" => {
            if frame.header("transaction").is_some() {
                return Action::Error;
            }
            let targets = match requested_recipients(frame.header("x-clipcascade-recipients")) {
                Ok(targets) => targets,
                Err(()) => return Action::Error,
            };
            match destination {
                Some("/app/cliptext") => {
                    let Ok(publication) = legacy::decode(&frame.body) else {
                        return Action::Error;
                    };
                    if let Some(targets) = targets {
                        backend
                            .publish_targeted_socket(
                                handle,
                                TargetedPublication {
                                    body: publication.body,
                                    content_size: publication.content_size,
                                    targets,
                                    kind: DeliveryKind::TargetedJson,
                                },
                            )
                            .await
                            .unwrap_or(false)
                    } else {
                        backend
                            .publish_socket(handle, publication.body, publication.content_size)
                            .await
                            .unwrap_or(false)
                    }
                }
                Some("/app/clipbinary") => {
                    let Some(targets) = targets else {
                        return Action::Error;
                    };
                    let Ok(size) = ccb1::decode(&frame.body) else {
                        return Action::Error;
                    };
                    backend
                        .publish_targeted_socket(
                            handle,
                            TargetedPublication {
                                body: frame.body.clone(),
                                content_size: Some(size),
                                targets,
                                kind: DeliveryKind::Ccb1,
                            },
                        )
                        .await
                        .unwrap_or(false)
                }
                _ => return Action::Error,
            }
        }
        "DISCONNECT" if destination.is_none() && frame.body.is_empty() => {
            return if let Some(receipt) = frame.header("receipt") {
                if control(
                    backend,
                    handle,
                    "RECEIPT",
                    &[("receipt-id", receipt)],
                    version,
                    true,
                )
                .await
                {
                    Action::Drain
                } else {
                    Action::Close
                }
            } else {
                Action::Close
            };
        }
        _ => return Action::Error,
    };
    if !success {
        return Action::Close;
    }
    if let Some(receipt) = frame.header("receipt")
        && !control(
            backend,
            handle,
            "RECEIPT",
            &[("receipt-id", receipt)],
            version,
            false,
        )
        .await
    {
        return Action::Close;
    }
    Action::Continue
}

/// Bounded syntax only. Resolving IDs and checking sender authority happen in
/// the owner/Core, so an old discovery response cannot grant delivery rights.
fn requested_recipients(value: Option<&str>) -> Result<Option<Vec<String>>, ()> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.len() > 32768 {
        return Err(());
    }
    let mut recipients = Vec::new();
    for id in value.split(',') {
        if recipients.len() == 256
            || id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(());
        }
        recipients.push(id.to_owned());
    }
    Ok(Some(recipients))
}

fn valid_subscription(id: &str, version: Version) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && !id.contains('\0')
        && (version != Version::V10 || !id.contains('\n'))
        // With the accepted CRLF extension, a final raw CR would be consumed
        // as part of the line ending. Interior CR is literal in STOMP 1.0/1.1.
        && (version == Version::V12 || !id.ends_with('\r'))
}

fn heartbeat_request(header: Option<&str>) -> Result<u64, ()> {
    let Some(header) = header else {
        return Ok(0);
    };
    let Some((send, receive)) = header.split_once(',') else {
        return Err(());
    };
    for value in [send, receive] {
        if value.is_empty()
            || !value.bytes().all(|byte| byte.is_ascii_digit())
            || value.parse::<u32>().is_err()
        {
            return Err(());
        }
    }
    receive.parse().map_err(|_| ())
}

async fn control(
    backend: &Backend,
    handle: &SocketHandle,
    command: &str,
    headers: &[(&str, &str)],
    version: Version,
    close: bool,
) -> bool {
    let Ok(bytes) = stomp::encode(command, headers, &[], version) else {
        return false;
    };
    backend
        .queue_control(handle, bytes, close)
        .await
        .unwrap_or(false)
}

async fn protocol_error(backend: &Backend, handle: &SocketHandle, version: Version) -> bool {
    control(
        backend,
        handle,
        "ERROR",
        &[("message", "Unsupported or malformed STOMP frame")],
        version,
        true,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{Bootstrap, Credentials};
    use axum_login::AuthnBackend;
    use sha3::{Digest, Sha3_512};
    use tokio::sync::mpsc;

    async fn authenticated_socket() -> (Backend, Socket) {
        let backend = Backend::open(
            "sqlite::memory:",
            Some(Bootstrap {
                username: "admin".into(),
                password: "protocol-test-password".into(),
            }),
            Duration::from_secs(3600),
        )
        .await
        .unwrap();
        let user = backend
            .authenticate(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: "admin".into(),
                password: hex::encode(Sha3_512::digest(b"protocol-test-password")),
            })
            .await
            .unwrap()
            .unwrap();
        let socket = backend.open_socket(user.login_id).await.unwrap().unwrap();
        (backend, socket)
    }

    #[tokio::test]
    async fn negotiated_heartbeat_and_disconnect_receipt_use_the_real_writer() {
        let (backend, socket) = authenticated_socket().await;
        let (handle, queue, closed) = socket.into_parts();
        let (input_tx, input_rx) = mpsc::unbounded_channel();
        let (output_tx, mut output_rx) = mpsc::unbounded_channel();
        let version = Arc::new(AtomicU8::new(12));
        let sink = Box::pin(futures_util::sink::unfold(
            output_tx,
            |tx, message| async move {
                tx.send(message).map_err(|_| ())?;
                Ok::<_, ()>(tx)
            },
        ));
        let writer = delivery::run_writer(
            backend.clone(),
            handle.clone(),
            queue,
            closed.clone(),
            sink,
            |item| encode_outbound(item, Version::V12),
        );
        let reader = read(
            tokio_stream::wrappers::UnboundedReceiverStream::new(input_rx),
            &backend,
            &handle,
            closed,
            version,
            4096,
        );
        tokio::time::pause();
        let driver = async {
            input_tx
                .send(Ok(Message::Binary(Bytes::from_static(
                    b"CONNECT\naccept-version:1.2\nhost:localhost\nheart-beat:0,10\n\n\0",
                ))))
                .unwrap();
            let connected = output_rx.recv().await.unwrap();
            assert!(connected.into_text().unwrap().starts_with("CONNECTED\n"));
            let start = Instant::now();
            assert_eq!(output_rx.recv().await.unwrap().into_text().unwrap(), "\n");
            assert!(
                (Duration::from_secs(20)..=Duration::from_millis(20_002))
                    .contains(&start.elapsed())
            );
            input_tx
                .send(Ok(Message::Binary(Bytes::from_static(
                    b"DISCONNECT\nreceipt:finished\n\n\0",
                ))))
                .unwrap();
            let receipt = output_rx.recv().await.unwrap().into_text().unwrap();
            assert!(receipt.starts_with("RECEIPT\n"));
            assert!(receipt.contains("receipt-id:finished\n"));
        };
        let (drain, (), ()) = tokio::join!(reader, writer, driver);
        assert!(drain);
        backend.disconnect_socket(&handle).await.unwrap();
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn only_stomp_10_ignores_a_subscribe_body() {
        let (backend, socket) = authenticated_socket().await;
        let (handle, _queue, _closed) = socket.into_parts();
        assert!(backend.connect_socket(&handle, false, None).await.unwrap());
        let frame = Frame {
            command: "SUBSCRIBE".into(),
            headers: vec![
                ("destination".into(), "/user/queue/cliptext".into()),
                ("id".into(), "old-client".into()),
            ],
            body: Bytes::from_static(b"ignored\0\xff"),
        };
        assert!(matches!(
            command(&backend, &handle, &frame, Version::V10).await,
            Action::Continue
        ));
        for version in [Version::V11, Version::V12] {
            assert!(matches!(
                command(&backend, &handle, &frame, version).await,
                Action::Error
            ));
        }
        backend.disconnect_socket(&handle).await.unwrap();
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn incomplete_connect_has_a_deadline_even_when_heartbeats_arrive() {
        let (backend, socket) = authenticated_socket().await;
        let (handle, _queue, closed) = socket.into_parts();
        let (input_tx, input_rx) = mpsc::unbounded_channel();
        input_tx
            .send(Ok(Message::Binary(Bytes::from_static(b"\nCONNECT\n"))))
            .unwrap();
        tokio::time::pause();
        let start = Instant::now();
        assert!(
            !read(
                tokio_stream::wrappers::UnboundedReceiverStream::new(input_rx),
                &backend,
                &handle,
                closed,
                Arc::new(AtomicU8::new(12)),
                4096
            )
            .await
        );
        assert!(
            (CONNECT_TIMEOUT..=CONNECT_TIMEOUT + Duration::from_millis(2))
                .contains(&start.elapsed())
        );
        backend.disconnect_socket(&handle).await.unwrap();
        backend.shutdown().await.unwrap();
    }

    #[test]
    fn origin_policy_is_explicit_and_not_inferred_from_client_credentials() {
        let mut headers = HeaderMap::new();
        assert!(origin_allowed(&headers, "https://clipboard.example"));
        headers.insert(header::ORIGIN, "https://evil.example".parse().unwrap());
        assert!(!origin_allowed(&headers, "https://clipboard.example"));
        assert!(origin_allowed(&headers, "*"));
        headers.insert(header::ORIGIN, "https://clipboard.example".parse().unwrap());
        assert!(origin_allowed(&headers, "https://clipboard.example"));
        assert!(!origin_allowed(&headers, "https://clipboard.example.evil"));
    }

    #[test]
    fn heartbeat_header_requires_two_bounded_unsigned_decimal_integers() {
        assert_eq!(heartbeat_request(None), Ok(0));
        assert_eq!(heartbeat_request(Some("1000,2000")), Ok(2000));
        for input in ["", "0", "+1,0", "0,-1", "0,0,0", "1, 2", "0,4294967296"] {
            assert_eq!(heartbeat_request(Some(input)), Err(()));
        }
    }
    #[test]
    fn target_syntax_is_bounded_and_does_not_conflate_absent_with_empty() {
        assert_eq!(requested_recipients(None), Ok(None));
        assert_eq!(
            requested_recipients(Some("a,a,b-_2")),
            Ok(Some(vec!["a".into(), "a".into(), "b-_2".into()]))
        );
        for value in ["", ",", "a,", ",a", "a, b", "../a", "é", "a\0b"] {
            assert_eq!(requested_recipients(Some(value)), Err(()));
        }
        assert!(requested_recipients(Some(&"a".repeat(128))).is_ok());
        assert!(requested_recipients(Some(&"a".repeat(129))).is_err());
        assert!(requested_recipients(Some(&vec!["a"; 256].join(","))).is_ok());
        assert!(requested_recipients(Some(&vec!["a"; 257].join(","))).is_err());
        assert!(requested_recipients(Some(&vec!["a".repeat(128); 256].join(","))).is_err());
    }

    #[test]
    fn ccb1_outbound_is_binary_stomp_with_exact_body_length_for_every_version() {
        let body = Bytes::from_static(b"CCB1\0\0\0\x02{}\0\xff\x80");
        for version in [Version::V10, Version::V11, Version::V12] {
            let encoded = encode_outbound(
                &Outbound::Clipboard {
                    body: body.clone(),
                    subscription: Arc::from("target"),
                    message_id: 42,
                    binary: true,
                },
                version,
            )
            .unwrap();
            let Message::Binary(bytes) = encoded else {
                panic!("CCB1 must use a binary WebSocket message");
            };
            let boundary = bytes.windows(2).position(|w| w == b"\n\n").unwrap() + 2;
            assert_eq!(&bytes[boundary..bytes.len() - 1], body.as_ref());
            assert_eq!(bytes.last(), Some(&0));
            let headers = std::str::from_utf8(&bytes[..boundary]).unwrap();
            assert!(headers.contains("content-type:application/octet-stream\n"));
            assert!(headers.contains(&format!("content-length:{}\n", body.len())));
        }
        assert!(matches!(
            encode_outbound(
                &Outbound::Clipboard {
                    body: Bytes::from_static(b"{}"),
                    subscription: Arc::from("legacy"),
                    message_id: 1,
                    binary: false,
                },
                Version::V12
            ),
            Some(Message::Text(_))
        ));
    }
}
