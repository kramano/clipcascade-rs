//! Signaling only: serialized peer transitions and bounded transport admission.
use crate::{
    auth::Backend,
    delivery::{
        Budget, CONNECTION_BYTES, CONNECTION_MESSAGES, PROCESS_BYTES, PROCESS_MESSAGES, USER_BYTES,
        USER_MESSAGES, WRITE_TIMEOUT,
    },
};
use axum::extract::ws::{CloseFrame, Message, WebSocket};
use clipcascade_rs::p2p::{Bucket, Core, Delivery, Effect, Key, Kind, Limits};
use futures_util::{Sink, SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{OwnedSemaphorePermit, mpsc, watch},
    time::Instant,
};

#[derive(Clone, Debug)]
pub struct Settings {
    pub enabled: bool,
    pub stun_url: String,
    pub limits: Limits,
    pub rate: u32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            stun_url: "stun:stun.l.google.com:19302".into(),
            limits: Limits {
                global: None,
                per_user: None,
            },
            rate: 0,
        }
    }
}
impl Settings {
    pub fn from_env() -> Result<Self, String> {
        use crate::config::value;
        fn cap(name: &str) -> Result<Option<usize>, String> {
            let raw = value(name, "-1")?;
            if raw == "-1" {
                return Ok(None);
            }
            raw.parse::<usize>()
                .map(Some)
                .map_err(|_| format!("{name} must be -1 or a nonnegative integer"))
        }
        let rate = value("CLIPCASCADE_P2P_SIGNALING_RATE_LIMIT_PER_SEC", "-1")?
            .parse::<i64>()
            .map_err(|_| "P2P rate must be an integer")?;
        Ok(Self {
            enabled: value("CLIPCASCADE_P2P_ENABLED", "false")?
                .parse()
                .map_err(|_| "CLIPCASCADE_P2P_ENABLED must be true or false")?,
            stun_url: value("CLIPCASCADE_P2P_STUN_URL", "stun:stun.l.google.com:19302")?,
            limits: Limits {
                global: cap("CLIPCASCADE_MAX_WS_GLOBAL_CONNECTIONS")?,
                per_user: cap("CLIPCASCADE_MAX_WS_CONNECTIONS_PER_USER")?,
            },
            rate: u32::try_from(rate.max(0)).map_err(|_| "P2P rate exceeds u32")?,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Authorization {
    epoch: u128,
    target: Key,
    delivery: Option<Delivery>,
}
struct Queued {
    message: Message,
    close_after: Option<u16>,
    authorization: Authorization,
    _permits: Vec<OwnedSemaphorePermit>,
}
struct Connection {
    key: Key,
    login: usize,
    user: u64,
    tx: mpsc::Sender<Queued>,
    close: watch::Sender<Option<u16>>,
    budget: Budget,
    user_budget: Budget,
    rate: u32,
    bucket: Option<Bucket>,
}
struct State {
    epoch: u128,
    core: Core,
    sockets: HashMap<u64, Connection>,
    users: HashMap<u64, Budget>,
    process: Budget,
    next: u64,
    next_payload: u64,
    accepting: bool,
    // Same mutex protects mutation and start_send. A monotone revision makes
    // auth-owner checks transferable without holding a gate across any await.
    revision: Option<u64>,
    clock: Instant,
}
#[derive(Clone)]
pub(crate) struct Network(Arc<Mutex<State>>);
impl Default for Network {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(State {
            epoch: tower_sessions::session::Id::default().0 as u128,
            core: Core::default(),
            sockets: HashMap::new(),
            users: HashMap::new(),
            process: Budget::new(PROCESS_MESSAGES, PROCESS_BYTES),
            next: 0,
            next_payload: 0,
            accepting: true,
            revision: Some(0),
            clock: Instant::now(),
        })))
    }
}
struct Lease {
    network: Network,
    key: Key,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.network.close(self.key, 1000);
    }
}
pub(crate) struct Socket {
    lease: Lease,
    queue: mpsc::Receiver<Queued>,
    closed: watch::Receiver<Option<u16>>,
}
pub(crate) struct Ticket {
    network: Network,
    revision: u64,
    expires: Instant,
}
impl Ticket {
    fn start<T>(self, send: impl FnOnce() -> T) -> Option<T> {
        let state = self.network.0.lock().expect("P2P gate poisoned");
        (state.revision == Some(self.revision) && Instant::now() < self.expires).then(send)
    }
}

fn uuid_text(id: u128) -> String {
    let s = format!("{id:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    )
}
fn parse_uuid(s: &str) -> Option<u128> {
    if s.len() != 36 || ![8, 13, 18, 23].into_iter().all(|n| s.as_bytes()[n] == b'-') {
        return None;
    }
    let id = u128::from_str_radix(&s.replace('-', ""), 16).ok()?;
    (uuid_text(id) == s).then_some(id)
}
impl Network {
    pub fn open(&self, login: usize, user: u64, settings: Settings) -> Option<Socket> {
        let mut s = self.0.lock().expect("P2P gate poisoned");
        if !s.accepting || s.revision.is_none() {
            return None;
        }
        let event = u64::try_from(login).ok()?;
        let id = s.core.register_login(user, event)?;
        let connection = s.next.checked_add(1)?;
        s.next = connection;
        // Reuse the existing cryptographic session ID generator, setting UUIDv4 bits.
        let mut bytes = tower_sessions::session::Id::default().0.to_be_bytes();
        bytes[6] = (bytes[6] & 15) | 0x40;
        bytes[8] = (bytes[8] & 63) | 0x80;
        let (key, effects) =
            s.core
                .join(id, connection, u128::from_be_bytes(bytes), settings.limits);
        let key = key?;
        let (tx, queue) = mpsc::channel(CONNECTION_MESSAGES);
        let (close, closed) = watch::channel(None);
        let user_budget = s
            .users
            .entry(user)
            .or_insert_with(|| Budget::new(USER_MESSAGES, USER_BYTES))
            .clone();
        s.sockets.insert(
            connection,
            Connection {
                key,
                login,
                user,
                tx,
                close,
                budget: Budget::new(CONNECTION_MESSAGES, CONNECTION_BYTES),
                user_budget,
                rate: settings.rate,
                bucket: None,
            },
        );
        s.advance();
        s.effects(effects, 1008);
        Some(Socket {
            lease: Lease {
                network: self.clone(),
                key,
            },
            queue,
            closed,
        })
    }
    pub fn revoke_login(&self, login: usize) {
        let mut s = self.0.lock().expect("P2P gate poisoned");
        if let Some(id) = s.core.logins().iter().position(|l| l.event == login as u64) {
            let effects = s.core.logout(id);
            s.advance();
            s.effects(effects, 1008);
        }
    }
    pub fn revoke_user(&self, user: u64) {
        let mut s = self.0.lock().expect("P2P gate poisoned");
        let effects = s.core.revoke(user);
        s.advance();
        s.effects(effects, 1008);
    }
    pub fn close_all(&self) {
        let mut s = self.0.lock().expect("P2P gate poisoned");
        s.accepting = false;
        let keys: Vec<_> = s.sockets.values().map(|c| c.key).collect();
        for key in keys {
            s.close(key, 1001);
        }
    }
    fn close(&self, key: Key, code: u16) {
        self.0.lock().expect("P2P gate poisoned").close(key, code);
    }
    pub fn admit(
        &self,
        authorization: Authorization,
        deadlines: &HashMap<usize, Instant>,
    ) -> Option<Ticket> {
        let s = self.0.lock().expect("P2P gate poisoned");
        if authorization.epoch != s.epoch {
            return None;
        }
        let c = s.sockets.get(&authorization.target.connection)?;
        if c.key != authorization.target || !s.core.is_live(c.key) {
            return None;
        }
        let mut expires = *deadlines.get(&c.login)?;
        if let Some(d) = authorization.delivery {
            if d.target != c.key || !s.core.delivery_is_current(&d) {
                return None;
            }
            expires = expires.min(*deadlines.get(&s.sockets.get(&d.sender.connection)?.login)?);
        }
        Some(Ticket {
            network: self.clone(),
            revision: s.revision?,
            expires,
        })
    }
    fn control(&self, key: Key, message: Message) {
        self.control_after(key, message, None);
    }
    fn control_after(&self, key: Key, message: Message, close_after: Option<u16>) {
        let mut s = self.0.lock().expect("P2P gate poisoned");
        if !s.enqueue_after(key, message, None, close_after) {
            s.close(key, 1008);
        }
    }
    fn authorization(&self, key: Key) -> Authorization {
        Authorization {
            epoch: self.0.lock().expect("P2P gate poisoned").epoch,
            target: key,
            delivery: None,
        }
    }
    pub(crate) fn input(&self, authorization: Authorization, text: String) {
        if authorization.epoch != self.0.lock().expect("P2P gate poisoned").epoch {
            return;
        }
        self.text(authorization.target, text);
    }
    fn text(&self, key: Key, text: String) {
        let mut s = self.0.lock().expect("P2P gate poisoned");
        let now = s.clock.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        let Some(c) = s.sockets.get_mut(&key.connection).filter(|c| c.key == key) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        if !c
            .bucket
            .get_or_insert_with(|| Bucket::new(c.rate, now))
            .consume(now)
        {
            return;
        }
        // Jackson treats a whitespace-only document as no tree, after charging it.
        if text
            .bytes()
            .all(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t'))
        {
            return;
        }
        let Ok(mut value) = serde_json::from_str::<Value>(&text) else {
            s.close(key, 1011);
            return;
        };
        let kind = match value.get("type").and_then(Value::as_str) {
            Some("OFFER") => Kind::Offer,
            Some("ANSWER") => Kind::Answer,
            Some("ICE_CANDIDATE") => Kind::IceCandidate,
            _ => return,
        };
        let Some(target) = value
            .get("toPeerId")
            .and_then(Value::as_str)
            .and_then(parse_uuid)
        else {
            return;
        };
        let Some(payload) = s.next_payload.checked_add(1) else {
            s.close(key, 1008);
            return;
        };
        s.next_payload = payload;
        let Some(d) = s.core.route(key, target, kind, payload) else {
            return;
        };
        let canonical = uuid_text(s.core.peers()[key.generation].uuid);
        let text = if value.get("fromPeerId").and_then(Value::as_str) == Some(&canonical) {
            text
        } else {
            value["fromPeerId"] = Value::String(canonical);
            value.to_string()
        };
        if !s.enqueue(d.target, Message::Text(text.into()), Some(d)) {
            s.close(d.target, 1008);
        }
    }
}
impl State {
    fn advance(&mut self) {
        self.revision = self.revision.and_then(|r| r.checked_add(1));
    }
    fn close(&mut self, key: Key, code: u16) {
        let effects = self.core.leave(key);
        if !effects.is_empty() {
            self.advance();
            self.effects(effects, code);
        }
    }
    fn effects(&mut self, effects: Vec<Effect>, code: u16) {
        // Iterative overflow cleanup: each failure retires a live key exactly once.
        let mut work: VecDeque<_> = effects.into_iter().map(|effect| (effect, code)).collect();
        while let Some((effect, code)) = work.pop_front() {
            let (key, message) = match effect {
                Effect::Close(key) => {
                    if self
                        .sockets
                        .get(&key.connection)
                        .is_some_and(|c| c.key == key)
                    {
                        let c = self
                            .sockets
                            .remove(&key.connection)
                            .expect("present socket");
                        c.close.send_replace(Some(code));
                    }
                    continue;
                }
                Effect::AssignedId { target, uuid } => (
                    target,
                    json!({"type":"ASSIGNED_ID", "peerId":uuid_text(uuid)}),
                ),
                Effect::PeerList { target, peers } => (
                    target,
                    json!({"type":"PEER_LIST", "peers":peers.iter().map(|p| uuid_text(p.uuid)).collect::<Vec<_>>()}),
                ),
            };
            if self.core.is_live(key)
                && !self.enqueue(key, Message::Text(message.to_string().into()), None)
            {
                let effects = self.core.leave(key);
                self.advance();
                work.extend(effects.into_iter().map(|effect| (effect, 1008)));
            }
        }
        // Queue reservations can outlive a disconnected socket. Retain the same
        // account budget until those permits have gone too.
        self.users.retain(|user, budget| {
            self.sockets.values().any(|c| c.user == *user) || budget.in_use()
        });
    }
    fn enqueue(&mut self, key: Key, message: Message, delivery: Option<Delivery>) -> bool {
        self.enqueue_after(key, message, delivery, None)
    }
    fn enqueue_after(
        &mut self,
        key: Key,
        message: Message,
        delivery: Option<Delivery>,
        close_after: Option<u16>,
    ) -> bool {
        let Some(c) = self.sockets.get(&key.connection).filter(|c| c.key == key) else {
            return false;
        };
        let bytes = match &message {
            Message::Text(t) => t.len(),
            Message::Binary(b) | Message::Ping(b) | Message::Pong(b) => b.len(),
            Message::Close(_) => 128,
        };
        let reserve = || -> Option<Vec<OwnedSemaphorePermit>> {
            let bytes = u32::try_from(bytes).ok()?;
            Some(
                c.budget
                    .reserve(bytes)?
                    .into_iter()
                    .chain(c.user_budget.reserve(bytes)?)
                    .chain(self.process.reserve(bytes)?)
                    .collect(),
            )
        };
        reserve().is_some_and(|permits| {
            c.tx.try_send(Queued {
                message,
                close_after,
                authorization: Authorization {
                    epoch: self.epoch,
                    target: key,
                    delivery,
                },
                _permits: permits,
            })
            .is_ok()
        })
    }
}

async fn closing(mut closed: watch::Receiver<Option<u16>>) -> u16 {
    loop {
        if let Some(code) = *closed.borrow() {
            return code;
        }
        if closed.changed().await.is_err() {
            return 1001;
        }
    }
}
async fn close_frame<S: Sink<Message> + Unpin>(sink: &mut S, code: u16) {
    let _ = tokio::time::timeout(WRITE_TIMEOUT, async {
        let _ = sink
            .send(Message::Close(Some(CloseFrame {
                code,
                reason: "".into(),
            })))
            .await;
        // Tungstenite may already have queued the peer's close reply while
        // reading. Sending another close then fails, but flushing is needed.
        let _ = sink.flush().await;
    })
    .await;
}
async fn write_one<S: Sink<Message> + Unpin>(
    backend: &Backend,
    queued: &Queued,
    sink: &mut S,
) -> Result<(), ()> {
    std::future::poll_fn(|cx| Pin::new(&mut *sink).poll_ready(cx))
        .await
        .map_err(|_| ())?;
    loop {
        let Some(ticket) = backend
            .admit_p2p(queued.authorization)
            .await
            .map_err(|_| ())?
        else {
            return Ok(());
        };
        if let Some(result) =
            ticket.start(|| Pin::new(&mut *sink).start_send(queued.message.clone()))
        {
            result.map_err(|_| ())?;
            return sink.flush().await.map_err(|_| ());
        }
    }
}
async fn writer<S: Sink<Message> + Unpin>(
    backend: Backend,
    mut queue: mpsc::Receiver<Queued>,
    closed: watch::Receiver<Option<u16>>,
    mut sink: S,
) {
    loop {
        let item = tokio::select! { biased;
            code = closing(closed.clone()) => { close_frame(&mut sink, code).await; return; }
            item = queue.recv() => match item { Some(item) => item, None => return }
        };
        // Previously admitted bytes may still flush. Close bypasses the queue,
        // with the same bounded deadline; a blocked transport is then dropped.
        let outcome = tokio::select! { biased;
            code = closing(closed.clone()) => { close_frame(&mut sink, code).await; return; },
            result = tokio::time::timeout(WRITE_TIMEOUT, write_one(&backend, &item, &mut sink)) => result,
        };
        if !matches!(outcome, Ok(Ok(()))) {
            return;
        }
        if let Some(code) = item.close_after {
            close_frame(&mut sink, code).await;
            return;
        }
    }
}
pub async fn serve(mut transport: WebSocket, backend: Backend, socket: Option<Socket>) {
    let Some(socket) = socket else {
        close_frame(&mut transport, 1008).await;
        return;
    };
    let Socket {
        lease,
        queue,
        closed,
    } = socket;
    let key = lease.key;
    let network = &lease.network;
    let (sink, mut stream) = transport.split();
    let writer = writer(backend.clone(), queue, closed, sink);
    let authorization = network.authorization(key);
    let reader = async {
        let mut last_pong = Instant::now();
        let mut ping =
            tokio::time::interval_at(last_pong + Duration::from_secs(40), Duration::from_secs(40));
        ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ping.tick() => {
                    let stale = last_pong.elapsed().as_millis() > 120_000;
                    if stale {
                        network.control_after(key, Message::Ping(Default::default()), Some(1001));
                        return true;
                    }
                    network.control(key, Message::Ping(Default::default()));
                }
                frame = stream.next() => match frame {
                    Some(Ok(Message::Text(t))) => if backend.p2p_text(authorization, t.to_string()).await.is_err() { return false; },
                    Some(Ok(Message::Binary(b))) => if backend.p2p_text(authorization, String::from_utf8_lossy(&b).into_owned()).await.is_err() { return false; },
                    Some(Ok(Message::Pong(_))) => last_pong = Instant::now(),
                    // Tungstenite queues and flushes the matching automatic
                    // pong on the next read; another queued Pong would duplicate it.
                    Some(Ok(Message::Ping(_))) => {},
                    Some(Ok(Message::Close(frame))) => {
                        network.close(key, frame.map_or(1000, |frame| frame.code));
                        return true;
                    }
                    None | Some(Err(_)) => return false,
                }
            }
        }
    };
    tokio::pin!(writer, reader);
    tokio::select! { _ = &mut writer => {}, drain = &mut reader => { if drain { writer.await; } } }
    // The lease also retires this exact generation on cancellation/panic.
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{Bootstrap, Credentials};
    use axum_login::AuthnBackend;
    use sha3::{Digest, Sha3_512};
    use std::task::{Context, Poll};

    async fn backend() -> (Backend, crate::auth::User) {
        let backend = Backend::open_with_persistence(
            "sqlite::memory:",
            Some(Bootstrap {
                username: "admin".into(),
                password: "secret".into(),
            }),
            Duration::from_secs(3600),
            false,
        )
        .await
        .unwrap();
        let user = backend
            .authenticate(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: "admin".into(),
                password: hex::encode(Sha3_512::digest(b"secret")),
            })
            .await
            .unwrap()
            .unwrap();
        (backend, user)
    }
    fn signal(network: &Network, sender: Key, target: Key) {
        let id = network.0.lock().unwrap().core.peers()[target.generation].uuid;
        network.text(
            sender,
            json!({"type":"OFFER","toPeerId":uuid_text(id),"fromPeerId":"forged"}).to_string(),
        );
    }
    fn drain(socket: &mut Socket) {
        while socket.queue.try_recv().is_ok() {}
    }

    #[test]
    fn target_lookup_uses_exact_canonical_uuid_text() {
        let value = "12345678-abcd-4567-89ab-123456789abc";
        assert!(parse_uuid(value).is_some());
        assert!(parse_uuid(&value.to_uppercase()).is_none());
        assert!(parse_uuid(&format!("{value} ")).is_none());
        assert!(parse_uuid(&value.replace('-', "")).is_none());
    }

    #[tokio::test]
    async fn auth_snapshot_cannot_register_after_revoke_and_cancelled_open_releases_slot() {
        let (backend, user) = backend().await;
        let socket = backend
            .open_p2p(user.login_id, Settings::default())
            .await
            .unwrap()
            .unwrap();
        let network = socket.lease.network.clone();
        drop(socket);
        assert_eq!(network.0.lock().unwrap().core.count(None), 0);
        backend.revoke_login(user.login_id).await.unwrap();
        assert!(
            backend
                .open_p2p(user.login_id, Settings::default())
                .await
                .unwrap()
                .is_none()
        );
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn shutdown_seals_p2p_admission_and_notifies_waiting_upgrade() {
        let (backend, user) = backend().await;
        let socket = backend
            .open_p2p(user.login_id, Settings::default())
            .await
            .unwrap()
            .unwrap();
        backend.close_sockets().await.unwrap();
        assert_eq!(*socket.closed.borrow(), Some(1001));
        assert!(
            backend
                .open_p2p(user.login_id, Settings::default())
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(socket.lease.network.0.lock().unwrap().core.count(None), 0);
        drop(socket);
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn both_endpoint_generations_and_expiration_are_checked_at_start_send() {
        for sender_closes in [true, false] {
            let network = Network::default();
            let mut a = network.open(0, 10, Settings::default()).unwrap();
            let mut b = network.open(1, 10, Settings::default()).unwrap();
            drain(&mut a);
            drain(&mut b);
            signal(&network, a.lease.key, b.lease.key);
            let queued = b.queue.recv().await.unwrap();
            let deadlines = HashMap::from([
                (0, Instant::now() + Duration::from_secs(20)),
                (1, Instant::now() + Duration::from_secs(20)),
            ]);
            let ticket = network.admit(queued.authorization, &deadlines).unwrap();
            network.close(
                if sender_closes {
                    a.lease.key
                } else {
                    b.lease.key
                },
                1008,
            );
            assert!(ticket.start(|| panic!("revoked write admitted")).is_none());
            assert!(network.admit(queued.authorization, &deadlines).is_none());
            let c = network.open(1, 10, Settings::default()).unwrap();
            assert_ne!(b.lease.key, c.lease.key);
            assert!(network.admit(queued.authorization, &deadlines).is_none());
            let new_process = Network::default();
            let _replacement = new_process.open(0, 10, Settings::default()).unwrap();
            assert!(
                new_process
                    .admit(queued.authorization, &deadlines)
                    .is_none()
            );
        }
        let network = Network::default();
        let mut a = network.open(0, 1, Settings::default()).unwrap();
        let queued = a.queue.recv().await.unwrap();
        let deadlines = HashMap::from([(0, Instant::now())]);
        assert!(
            network
                .admit(queued.authorization, &deadlines)
                .unwrap()
                .start(|| panic!("expired"))
                .is_none()
        );
    }

    #[tokio::test]
    async fn queue_message_and_byte_overflow_retire_peer_and_release_every_permit() {
        for huge in [false, true] {
            let network = Network::default();
            let mut a = network.open(0, 1, Settings::default()).unwrap();
            let key = a.lease.key;
            drain(&mut a);
            if huge {
                network.control(key, Message::Text("x".repeat(CONNECTION_BYTES + 1).into()));
            } else {
                for _ in 0..=CONNECTION_MESSAGES {
                    network.control(key, Message::Ping(Default::default()));
                }
                assert_eq!(a.queue.len(), CONNECTION_MESSAGES);
            }
            assert_eq!(*a.closed.borrow(), Some(1008));
            assert_eq!(network.0.lock().unwrap().core.count(None), 0);
            drop(a);
            let s = network.0.lock().unwrap();
            assert!(!s.process.in_use());
            assert!(s.sockets.is_empty());
        }
    }

    #[derive(Clone, Default)]
    struct SinkState {
        ready: Arc<std::sync::atomic::AtomicBool>,
        started: Arc<Mutex<Vec<Message>>>,
    }
    struct ControlledSink {
        state: SinkState,
        fail: bool,
        stall_flush: bool,
    }
    impl Sink<Message> for ControlledSink {
        type Error = ();
        fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
            if self.fail {
                Poll::Ready(Err(()))
            } else if self.state.ready.load(std::sync::atomic::Ordering::SeqCst) {
                Poll::Ready(Ok(()))
            } else {
                Poll::Pending
            }
        }
        fn start_send(self: Pin<&mut Self>, message: Message) -> Result<(), ()> {
            self.state.started.lock().unwrap().push(message);
            Ok(())
        }
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
            if self.stall_flush {
                Poll::Pending
            } else {
                Poll::Ready(Ok(()))
            }
        }
        fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn actual_writer_drops_revoked_sender_after_poll_ready_wait() {
        let (backend, user) = backend().await;
        let mut a = backend
            .open_p2p(user.login_id, Settings::default())
            .await
            .unwrap()
            .unwrap();
        let mut b = backend
            .open_p2p(user.login_id, Settings::default())
            .await
            .unwrap()
            .unwrap();
        drain(&mut a);
        drain(&mut b);
        signal(&a.lease.network, a.lease.key, b.lease.key);
        let queued = b.queue.recv().await.unwrap();
        let state = SinkState::default();
        let mut sink = ControlledSink {
            state: state.clone(),
            fail: false,
            stall_flush: false,
        };
        let write = write_one(&backend, &queued, &mut sink);
        tokio::pin!(write);
        assert!(futures_util::poll!(&mut write).is_pending());
        backend.revoke_login(user.login_id).await.unwrap();
        state.ready.store(true, std::sync::atomic::Ordering::SeqCst);
        write.await.unwrap();
        assert!(state.started.lock().unwrap().is_empty());
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn stalled_and_broken_writers_release_queue_reservations() {
        for fail in [false, true] {
            let (backend, user) = backend().await;
            let socket = backend
                .open_p2p(user.login_id, Settings::default())
                .await
                .unwrap()
                .unwrap();
            let Socket {
                lease,
                queue,
                closed,
            } = socket;
            let state = SinkState::default();
            state.ready.store(true, std::sync::atomic::Ordering::SeqCst);
            let sink = ControlledSink {
                state,
                fail,
                stall_flush: !fail,
            };
            tokio::time::pause();
            writer(backend.clone(), queue, closed, sink).await;
            drop(lease);
            tokio::time::resume();
            let replacement = backend
                .open_p2p(
                    user.login_id,
                    Settings {
                        limits: Limits {
                            global: Some(1),
                            per_user: Some(1),
                        },
                        ..Settings::default()
                    },
                )
                .await
                .unwrap();
            assert!(replacement.is_some());
            drop(replacement);
            backend.shutdown().await.unwrap();
        }
    }
}
