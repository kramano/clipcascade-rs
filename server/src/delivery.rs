//! Bounded network effects and the transport admission boundary.
//!
//! Only the auth owner mutates Core. An admission ticket records the revision at
//! which that owner checked Core. Every eligibility mutation invalidates tickets
//! while holding the same short, synchronous gate used by Sink::start_send. No
//! mutex is held across poll_ready, flush, SQLite, or another await.
use std::{
    collections::{HashMap, HashSet},
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::extract::ws::Message;
use bytes::Bytes;
use clipcascade_rs::state::{
    Capabilities, ConnectionKey, Core, Delivery, DeliveryKind, Effect, Generation, LoginId,
    MessageId, Recipient, Status, SubscriptionId, UserId,
};
use futures_util::{Sink, SinkExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::time::Instant;

use crate::auth::Backend;

pub const CONNECTION_MESSAGES: usize = 64;
pub const CONNECTION_BYTES: usize = 4 * 1024 * 1024;
pub const USER_MESSAGES: usize = 256;
pub const USER_BYTES: usize = 16 * 1024 * 1024;
pub const PROCESS_MESSAGES: usize = 4096;
pub const PROCESS_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_CONNECTIONS: usize = 1024;
pub const MAX_USER_CONNECTIONS: usize = 64;
pub const MAX_SUBSCRIPTIONS: usize = 64;
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SocketId(u64);

#[derive(Clone)]
pub struct SocketHandle(Arc<Lease>);

struct Lease {
    id: SocketId,
    epoch: Arc<str>,
    backend: Backend,
    close: watch::Sender<bool>,
    pending_close: Arc<Mutex<HashSet<u64>>>,
}

impl Lease {
    fn close(&self) {
        self.close.send_replace(true);
        self.pending_close
            .lock()
            .expect("close queue poisoned")
            .insert(self.id.0);
        self.backend.disconnect_now(self.id);
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.close();
    }
}

// The reader may still own a handle when its writer is cancelled. Signal that
// exact socket on writer drop as well, without waiting for a global sweep.
struct WriterLifetime(SocketHandle);
impl Drop for WriterLifetime {
    fn drop(&mut self) {
        self.0.0.close();
    }
}

impl SocketHandle {
    pub fn session_id(&self) -> String {
        format!("{}-{}", self.0.epoch, self.0.id.0)
    }

    pub(crate) fn id(&self) -> SocketId {
        self.0.id
    }

    pub(crate) fn belongs_to(&self, backend: &Backend) -> bool {
        self.0.backend.same_owner(backend)
    }
}

pub struct Socket {
    handle: SocketHandle,
    receiver: mpsc::Receiver<Queued>,
    closed: watch::Receiver<bool>,
}

impl Socket {
    pub(crate) fn new(mut opened: OpenedSocket, backend: Backend) -> Self {
        // This synchronous handoff cannot be cancelled between disarming the
        // pending reply's guard and installing the handle's Lease.
        opened.reservation.id = None;
        Self {
            handle: SocketHandle(Arc::new(Lease {
                id: opened.id,
                epoch: opened.epoch,
                backend,
                close: opened.close,
                pending_close: opened.pending_close,
            })),
            receiver: opened.receiver,
            closed: opened.closed,
        }
    }

    pub fn into_parts(self) -> (SocketHandle, mpsc::Receiver<Queued>, watch::Receiver<bool>) {
        (self.handle, self.receiver, self.closed)
    }
}

pub(crate) struct OpenedSocket {
    pub id: SocketId,
    epoch: Arc<str>,
    receiver: mpsc::Receiver<Queued>,
    closed: watch::Receiver<bool>,
    close: watch::Sender<bool>,
    pending_close: Arc<Mutex<HashSet<u64>>>,
    reservation: OpenReservation,
}

// An owner reply can be delivered successfully and then dropped before the
// caller resumes open_socket to create a Lease. Track that reservation too.
struct OpenReservation {
    id: Option<SocketId>,
    pending_close: Arc<Mutex<HashSet<u64>>>,
}

impl Drop for OpenReservation {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            self.pending_close
                .lock()
                .expect("close queue poisoned")
                .insert(id.0);
        }
    }
}

pub enum Outbound {
    Control(Bytes),
    Clipboard {
        body: Bytes,
        subscription: Arc<str>,
        message_id: u64,
        binary: bool,
    },
}

pub(crate) struct TargetedPublication {
    pub body: Bytes,
    pub content_size: Option<u64>,
    pub targets: Vec<String>,
    pub kind: DeliveryKind,
}

pub struct Queued {
    outbound: Outbound,
    authorization: Authorization,
    close_after: bool,
    // Reservations live through flush, not just through removal from the channel.
    _reservation: Reservation,
}

#[derive(Clone, Copy)]
pub(crate) enum Authorization {
    Control,
    Delivery {
        delivery: Delivery,
        subscription: SubscriptionId,
    },
    Recipients {
        recipient: Recipient,
        subscription: SubscriptionId,
        revision: u64,
        account: u64,
    },
}

#[derive(Clone)]
pub(crate) struct Budget {
    messages: Arc<Semaphore>,
    bytes: Arc<Semaphore>,
}

impl Budget {
    pub(crate) fn new(messages: usize, bytes: usize) -> Self {
        Self {
            messages: Arc::new(Semaphore::new(messages)),
            bytes: Arc::new(Semaphore::new(bytes)),
        }
    }
    pub(crate) fn in_use(&self) -> bool {
        Arc::strong_count(&self.messages) > 1 || Arc::strong_count(&self.bytes) > 1
    }
    pub(crate) fn reserve(&self, bytes: u32) -> Option<[OwnedSemaphorePermit; 2]> {
        Some([
            self.messages.clone().try_acquire_owned().ok()?,
            self.bytes.clone().try_acquire_many_owned(bytes).ok()?,
        ])
    }
}

struct Reservation {
    _connection: [OwnedSemaphorePermit; 2],
    _user: [OwnedSemaphorePermit; 2],
    _process: [OwnedSemaphorePermit; 2],
}

struct Connection {
    login: usize,
    account: u64,
    key: Option<ConnectionKey>,
    subscriptions: HashMap<Arc<str>, SubscriptionId>,
    tx: mpsc::Sender<Queued>,
    close: watch::Sender<bool>,
    connection_budget: Budget,
    user_budget: Budget,
}

#[derive(Default)]
struct Revision(Option<u64>);

impl Revision {
    fn advance(&mut self) {
        self.0 = self.0.and_then(|value| value.checked_add(1));
    }
}

pub(crate) struct Ticket {
    gate: Arc<Mutex<Revision>>,
    revision: u64,
    expires_at: Instant,
}

impl Ticket {
    /// Consuming the ticket prevents replay. The closure is synchronous and must
    /// only call start_send on a ready transport, never block or await.
    fn start<T>(self, start_send: impl FnOnce() -> T) -> Option<T> {
        let gate = self.gate.lock().expect("transport admission gate poisoned");
        (gate.0 == Some(self.revision) && Instant::now() < self.expires_at).then(start_send)
    }
}

pub(crate) struct Network {
    sockets: HashMap<u64, Connection>,
    // Slot lookup remains generation-checked against the actual socket below.
    by_connection: HashMap<usize, u64>,
    pending_close: Arc<Mutex<HashSet<u64>>>,
    users: HashMap<u64, Budget>,
    process: Budget,
    gate: Arc<Mutex<Revision>>,
    next_socket: u64,
    next_subscription: u64,
    next_message: u64,
    accepting: bool,
    epoch: Arc<str>,
    updates_revision: u64,
    snapshot_revisions: HashMap<u64, u64>,
    dirty_accounts: HashSet<u64>,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            sockets: HashMap::new(),
            by_connection: HashMap::new(),
            pending_close: Arc::default(),
            users: HashMap::new(),
            process: Budget::new(PROCESS_MESSAGES, PROCESS_BYTES),
            gate: Arc::new(Mutex::new(Revision(Some(0)))),
            next_socket: 0,
            next_subscription: 0,
            next_message: 0,
            accepting: true,
            epoch: Arc::from(tower_sessions::session::Id::default().to_string()),
            updates_revision: 0,
            snapshot_revisions: HashMap::new(),
            dirty_accounts: HashSet::new(),
        }
    }
}

impl Network {
    pub(crate) fn open(&mut self, login: usize, account: u64) -> Option<OpenedSocket> {
        if !self.accepting
            || self.sockets.len() >= MAX_CONNECTIONS
            || self
                .sockets
                .values()
                .filter(|socket| socket.account == account)
                .count()
                >= MAX_USER_CONNECTIONS
            || self
                .gate
                .lock()
                .expect("admission gate poisoned")
                .0
                .is_none()
        {
            return None;
        }
        let id = self.next_socket.checked_add(1)?;
        self.next_socket = id;
        let (tx, receiver) = mpsc::channel(CONNECTION_MESSAGES);
        let (close, closed) = watch::channel(false);
        let user_budget = self
            .users
            .entry(account)
            .or_insert_with(|| Budget::new(USER_MESSAGES, USER_BYTES))
            .clone();
        self.sockets.insert(
            id,
            Connection {
                login,
                account,
                key: None,
                subscriptions: HashMap::new(),
                tx,
                close: close.clone(),
                connection_budget: Budget::new(CONNECTION_MESSAGES, CONNECTION_BYTES),
                user_budget,
            },
        );
        Some(OpenedSocket {
            id: SocketId(id),
            epoch: self.epoch.clone(),
            receiver,
            closed,
            close,
            pending_close: self.pending_close.clone(),
            reservation: OpenReservation {
                id: Some(SocketId(id)),
                pending_close: self.pending_close.clone(),
            },
        })
    }

    pub(crate) fn login(&self, id: SocketId) -> Option<usize> {
        self.sockets
            .get(&id.0)
            .filter(|socket| !*socket.close.borrow())
            .map(|socket| socket.login)
    }

    #[cfg(test)]
    pub(crate) fn socket_absent(&self, id: SocketId) -> bool {
        !self.sockets.contains_key(&id.0)
            && !self.by_connection.values().any(|&socket| socket == id.0)
    }

    #[cfg(test)]
    pub(crate) fn connect(
        &mut self,
        core: &mut Core,
        id: SocketId,
        no_self_echo: bool,
        limit: Option<u64>,
    ) -> bool {
        self.connect_with_capabilities(
            core,
            id,
            no_self_echo,
            limit,
            Capabilities {
                binary: false,
                recipient_updates: false,
            },
        )
    }

    pub(crate) fn connect_with_capabilities(
        &mut self,
        core: &mut Core,
        id: SocketId,
        no_self_echo: bool,
        limit: Option<u64>,
        capabilities: Capabilities,
    ) -> bool {
        let Some(socket) = self.sockets.get_mut(&id.0) else {
            return false;
        };
        if socket.key.is_some() || *socket.close.borrow() {
            return false;
        }
        let mut gate = self.gate.lock().expect("admission gate poisoned");
        let key = ConnectionKey {
            id: core.next_connection_id(),
            generation: Generation(0),
        };
        if core
            .connect_with_capabilities(
                LoginId(socket.login),
                key,
                no_self_echo,
                limit,
                capabilities,
            )
            .status
            != Status::Applied
        {
            return false;
        }
        socket.key = Some(key);
        self.by_connection.insert(key.id.0, id.0);
        gate.advance();
        true
    }

    pub(crate) fn subscribe(&mut self, core: &mut Core, id: SocketId, external: String) -> bool {
        let Some(socket) = self.sockets.get_mut(&id.0) else {
            return false;
        };
        let Some(key) = socket.key else {
            return false;
        };
        if external.len() > 256 || *socket.close.borrow() {
            return false;
        }
        // An active repeated external ID is idempotent even at the active cap;
        // unsubscribe/resubscribe receives a new identity, never reviving a frame.
        if socket.subscriptions.contains_key(external.as_str()) {
            return true;
        }
        if socket.subscriptions.len() >= MAX_SUBSCRIPTIONS {
            return false;
        }
        let Some(next) = self.next_subscription.checked_add(1) else {
            return false;
        };
        let mut gate = self.gate.lock().expect("admission gate poisoned");
        if core.subscribe(key, SubscriptionId(next)).status != Status::Applied {
            return false;
        }
        self.next_subscription = next;
        socket
            .subscriptions
            .insert(Arc::from(external), SubscriptionId(next));
        self.dirty_accounts.insert(socket.account);
        gate.advance();
        true
    }

    pub(crate) fn unsubscribe(&mut self, core: &mut Core, id: SocketId, external: &str) -> bool {
        let Some(socket) = self.sockets.get_mut(&id.0) else {
            return false;
        };
        let Some(key) = socket.key else {
            return false;
        };
        if *socket.close.borrow() {
            return false;
        }
        let Some(subscription) = socket.subscriptions.remove(external) else {
            return true;
        };
        let mut gate = self.gate.lock().expect("admission gate poisoned");
        core.unsubscribe(key, subscription);
        self.dirty_accounts.insert(socket.account);
        gate.advance();
        true
    }

    pub(crate) fn disconnect(&mut self, core: &mut Core, id: SocketId) {
        let Some(socket) = self.sockets.remove(&id.0) else {
            return;
        };
        let mut gate = self.gate.lock().expect("admission gate poisoned");
        if let Some(key) = socket.key {
            self.by_connection.remove(&key.id.0);
            core.disconnect(key);
        }
        socket.close.send_replace(true);
        self.dirty_accounts.insert(socket.account);
        gate.advance();
        drop(gate);
        drop(socket);
        // Old queues/writers may still own reservations after their socket was
        // removed. Keep that user's shared budget until every charge is returned.
        self.prune_user_budgets();
    }

    fn prune_user_budgets(&mut self) {
        // Besides this map, only live connections and outstanding reservations
        // retain these semaphores. This avoids scanning every connection for
        // every account on each mailbox command.
        self.users.retain(|_, budget| {
            Arc::strong_count(&budget.messages) > 1 || Arc::strong_count(&budget.bytes) > 1
        });
    }

    pub(crate) fn revoke_login(&mut self, core: &mut Core, login: usize) {
        let mut gate = self.gate.lock().expect("admission gate poisoned");
        core.revoke_login(LoginId(login));
        if let Some(login) = core.logins().get(login) {
            self.dirty_accounts.insert(login.user.0);
        }
        gate.advance();
        let mut pending = self.pending_close.lock().expect("close queue poisoned");
        for (&id, socket) in self
            .sockets
            .iter()
            .filter(|(_, socket)| socket.login == login)
        {
            socket.close.send_replace(true);
            pending.insert(id);
        }
    }

    pub(crate) fn revoke_user(&mut self, core: &mut Core, user: u64) {
        let mut gate = self.gate.lock().expect("admission gate poisoned");
        core.revoke_user(UserId(user));
        self.dirty_accounts.insert(user);
        gate.advance();
        let mut pending = self.pending_close.lock().expect("close queue poisoned");
        for (&id, socket) in self
            .sockets
            .iter()
            .filter(|(_, socket)| socket.account == user)
        {
            socket.close.send_replace(true);
            pending.insert(id);
        }
    }

    /// Lease drops register exact IDs even when the owner mailbox is full.
    /// Ordinary commands drain only those notifications, never all sockets.
    pub(crate) fn reap_pending(&mut self, core: &mut Core) {
        let closed = std::mem::take(&mut *self.pending_close.lock().expect("close queue poisoned"));
        for id in closed {
            self.disconnect(core, SocketId(id));
        }
    }

    pub(crate) fn reap(&mut self, core: &mut Core) {
        let closed: Vec<_> = self
            .sockets
            .iter()
            .filter_map(|(&id, socket)| {
                (*socket.close.borrow() || socket.tx.is_closed()).then_some(SocketId(id))
            })
            .collect();
        for id in closed {
            self.disconnect(core, id);
        }
        self.prune_user_budgets();
    }

    pub(crate) fn close_all(&mut self, core: &mut Core) {
        self.accepting = false;
        let ids: Vec<_> = self.sockets.keys().copied().map(SocketId).collect();
        for id in ids {
            self.disconnect(core, id);
        }
    }

    fn enqueue(
        &mut self,
        core: &mut Core,
        id: SocketId,
        outbound: Outbound,
        authorization: Authorization,
        close_after: bool,
    ) -> bool {
        let Some(socket) = self.sockets.get(&id.0) else {
            return false;
        };
        let bytes = match &outbound {
            Outbound::Control(bytes) => bytes.len(),
            Outbound::Clipboard {
                body, subscription, ..
            } => body
                .len()
                .saturating_add(subscription.len().saturating_mul(2))
                .saturating_add(256),
        };
        let reservation = u32::try_from(bytes).ok().and_then(|bytes| {
            Some(Reservation {
                _connection: socket.connection_budget.reserve(bytes)?,
                _user: socket.user_budget.reserve(bytes)?,
                _process: self.process.reserve(bytes)?,
            })
        });
        let sent = !*socket.close.borrow()
            && reservation.is_some_and(|reservation| {
                socket
                    .tx
                    .try_send(Queued {
                        outbound,
                        authorization,
                        close_after,
                        _reservation: reservation,
                    })
                    .is_ok()
            });
        if !sent {
            self.disconnect(core, id);
        }
        sent
    }

    pub(crate) fn control(
        &mut self,
        core: &mut Core,
        id: SocketId,
        bytes: Bytes,
        close_after: bool,
    ) -> bool {
        self.enqueue(
            core,
            id,
            Outbound::Control(bytes),
            Authorization::Control,
            close_after,
        )
    }

    pub(crate) fn publish(
        &mut self,
        core: &mut Core,
        id: SocketId,
        body: Bytes,
        content_size: Option<u64>,
    ) -> bool {
        let Some(sender) = self
            .sockets
            .get(&id.0)
            .filter(|socket| !*socket.close.borrow())
            .and_then(|socket| socket.key)
        else {
            return false;
        };
        let Some(next) = self.next_message.checked_add(1) else {
            return false;
        };
        self.next_message = next;
        let effects = core.publish(sender, MessageId(next), content_size);
        self.deliver(core, body, effects, next, false);
        true
    }

    pub(crate) fn publish_targeted(
        &mut self,
        core: &mut Core,
        id: SocketId,
        publication: TargetedPublication,
    ) -> bool {
        let Some(sender) = self
            .sockets
            .get(&id.0)
            .filter(|socket| !*socket.close.borrow())
            .and_then(|socket| socket.key)
        else {
            return false;
        };
        let Some(next) = self.next_message.checked_add(1) else {
            return false;
        };
        self.next_message = next;
        // Resolving a wire identity grants no authority. Core applies all policy,
        // including owner/capability/readiness, to the captured exact keys.
        let targets: Vec<_> = publication
            .targets
            .iter()
            .filter_map(|target| {
                let number = target
                    .strip_prefix(self.epoch.as_ref())?
                    .strip_prefix('-')?;
                // u64::parse also accepts a leading '+'. Wire session IDs are
                // opaque exact strings, not alternate spellings of an integer.
                if number.starts_with('0') || number.starts_with('+') {
                    return None;
                }
                let number: u64 = number.parse().ok()?;
                self.sockets.get(&number).and_then(|socket| socket.key)
            })
            .collect();
        let effects = core.publish_targeted(
            sender,
            MessageId(next),
            publication.content_size,
            &targets,
            publication.kind,
        );
        self.deliver(
            core,
            publication.body,
            effects,
            next,
            publication.kind == DeliveryKind::Ccb1,
        );
        true
    }

    fn socket_for(&self, key: ConnectionKey) -> Option<(u64, &Connection)> {
        let id = *self.by_connection.get(&key.id.0)?;
        let socket = self.sockets.get(&id)?;
        (socket.key == Some(key)).then_some((id, socket))
    }

    fn deliver(
        &mut self,
        core: &mut Core,
        body: Bytes,
        effects: Vec<Effect>,
        message_id: u64,
        binary: bool,
    ) {
        // Payload lives with the exact effect, never behind a reusable ID lookup.
        for effect in effects {
            let Effect::Deliver(delivery) = effect else {
                continue;
            };
            let Some((target, socket)) = self.socket_for(delivery.target) else {
                continue;
            };
            let subscriptions: Vec<_> = socket
                .subscriptions
                .iter()
                .map(|(external, &internal)| (external.clone(), internal))
                .collect();
            for (subscription, internal) in subscriptions {
                if !self.enqueue(
                    core,
                    SocketId(target),
                    Outbound::Clipboard {
                        body: body.clone(),
                        subscription,
                        message_id,
                        binary,
                    },
                    Authorization::Delivery {
                        delivery,
                        subscription: internal,
                    },
                    false,
                ) {
                    break;
                }
            }
        }
    }

    pub(crate) fn discover(&self, core: &Core, account: u64) -> serde_json::Value {
        let recipients: Vec<_> = core.discover(UserId(account)).iter().filter_map(|recipient| {
            self.socket_for(recipient.key)
                .map(|(id, _)| serde_json::json!({"id": format!("{}-{id}", self.epoch), "binary": recipient.binary}))
        }).collect();
        serde_json::json!({"format": "ccb1", "recipients": recipients})
    }

    pub(crate) fn refresh_updates(&mut self, core: &mut Core) {
        self.dirty_accounts.extend(self.users.keys().copied());
        self.flush_updates(core);
    }

    /// Called after each owner transition, before another command can obtain an
    /// admission ticket. Overflow may close a peer; drain the resulting dirty
    /// account again to publish a corrected snapshot, without recursive calls.
    pub(crate) fn flush_updates(&mut self, core: &mut Core) {
        if !self.accepting {
            self.dirty_accounts.clear();
            return;
        }
        while let Some(account) = self.dirty_accounts.iter().next().copied() {
            self.dirty_accounts.remove(&account);
            let recipients = core.recipient_updates(UserId(account));
            if recipients.is_empty() {
                self.snapshot_revisions.remove(&account);
                continue;
            }
            let Some(revision) = self
                .updates_revision
                .checked_add(1)
                .filter(|v| *v < (1u64 << 53))
            else {
                // JS clients require safe-integer revisions; never wrap or replay.
                self.close_all(core);
                self.dirty_accounts.clear();
                return;
            };
            self.updates_revision = revision;
            self.snapshot_revisions.insert(account, revision);
            self.gate.lock().expect("admission gate poisoned").advance();
            let mut snapshot = self.discover(core, account);
            snapshot["_cc_control"] = "relay-recipients".into();
            snapshot["version"] = 1.into();
            snapshot["epoch"] = self.epoch.as_ref().into();
            snapshot["revision"] = revision.into();
            let body: Bytes = serde_json::to_vec(&snapshot)
                .expect("fixed snapshot JSON")
                .into();
            let Some(message_id) = self.next_message.checked_add(1) else {
                self.close_all(core);
                return;
            };
            self.next_message = message_id;
            for recipient in recipients {
                let Some((id, socket)) = self.socket_for(recipient.key) else {
                    continue;
                };
                let subscriptions: Vec<_> = socket
                    .subscriptions
                    .iter()
                    .map(|(external, &internal)| (external.clone(), internal))
                    .collect();
                for (subscription, internal) in subscriptions {
                    if !self.enqueue(
                        core,
                        SocketId(id),
                        Outbound::Clipboard {
                            body: body.clone(),
                            subscription,
                            message_id,
                            binary: false,
                        },
                        Authorization::Recipients {
                            recipient,
                            subscription: internal,
                            revision,
                            account,
                        },
                        false,
                    ) {
                        break;
                    }
                }
            }
        }
    }

    pub(crate) fn admit(
        &self,
        core: &Core,
        id: SocketId,
        authorization: Authorization,
        expires_at: Instant,
    ) -> Option<Ticket> {
        let socket = self.sockets.get(&id.0)?;
        if *socket.close.borrow()
            || !core
                .logins()
                .get(socket.login)
                .is_some_and(|login| login.valid)
        {
            return None;
        }
        let valid = match authorization {
            Authorization::Control => true,
            Authorization::Recipients {
                recipient,
                subscription,
                revision,
                account,
            } => {
                socket.key == Some(recipient.key)
                    && socket.account == account
                    && self.snapshot_revisions.get(&account) == Some(&revision)
                    && socket
                        .subscriptions
                        .values()
                        .any(|&active| active == subscription)
                    && core.recipient_update_is_current(&recipient)
            }
            Authorization::Delivery {
                delivery,
                subscription,
            } => {
                socket.key == Some(delivery.target)
                    && socket
                        .subscriptions
                        .values()
                        .any(|&active| active == subscription)
                    && core.delivery_is_current(&delivery)
            }
        };
        if !valid {
            return None;
        }
        let revision = self.gate.lock().expect("admission gate poisoned").0?;
        Some(Ticket {
            gate: self.gate.clone(),
            revision,
            expires_at,
        })
    }
}

pub async fn wait_closed(mut closed: watch::Receiver<bool>) {
    if !*closed.borrow() {
        let _ = closed.changed().await;
    }
}

/// One task owns the sink. Payload and protocol control share its bounded queue;
/// close/revoke bypass that queue. An interrupted flush drops the sink instead of
/// waiting indefinitely for a WebSocket close handshake.
pub fn run_writer<S, F>(
    backend: Backend,
    handle: SocketHandle,
    mut receiver: mpsc::Receiver<Queued>,
    closed: watch::Receiver<bool>,
    mut sink: S,
    encode: F,
) -> impl std::future::Future<Output = ()>
where
    S: Sink<Message> + Unpin,
    F: Fn(&Outbound) -> Option<Message>,
{
    // Construct before the async block so even an unpolled, cancelled future
    // notifies the owner while another task still owns a reader handle.
    let writer_lifetime = WriterLifetime(handle.clone());
    async move {
        let _writer_lifetime = writer_lifetime;
        loop {
            let queued = tokio::select! {
                biased;
                () = wait_closed(closed.clone()) => break,
                item = receiver.recv() => match item { Some(item) => item, None => break },
            };
            let result = tokio::select! {
                biased;
                () = wait_closed(closed.clone()) => break,
                result = tokio::time::timeout(WRITE_TIMEOUT, write_one(&backend, &handle, &queued, &mut sink, &encode)) => result,
            };
            if !matches!(result, Ok(Ok(()))) || queued.close_after {
                break;
            }
        }
        // Includes pending frames and the currently flushing frame's permits. Drop
        // order cannot permit another write: the writer guard signals close on exit.
        drop(receiver);
    }
}

async fn write_one<S, F>(
    backend: &Backend,
    handle: &SocketHandle,
    queued: &Queued,
    sink: &mut S,
    encode: &F,
) -> Result<(), ()>
where
    S: Sink<Message> + Unpin,
    F: Fn(&Outbound) -> Option<Message>,
{
    std::future::poll_fn(|cx| Pin::new(&mut *sink).poll_ready(cx))
        .await
        .map_err(|_| ())?;
    // Encoding is outside the gate. Queue accounting includes the shared body;
    // the bounded frame encoder and transport have their own additional buffers.
    let mut message = Some(encode(&queued.outbound).ok_or(())?);
    loop {
        let ticket = backend
            .admit_write(handle, queued.authorization)
            .await
            .map_err(|_| ())?;
        let Some(ticket) = ticket else {
            return Ok(());
        };
        if let Some(result) = ticket
            .start(|| Pin::new(&mut *sink).start_send(message.take().expect("ticket starts once")))
        {
            result.map_err(|_| ())?;
            return sink.flush().await.map_err(|_| ());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{Bootstrap, Credentials};
    use axum_login::AuthnBackend;
    use clipcascade_rs::state::{AuthEventId, UserId};
    use futures_util::{Stream, StreamExt};
    use sha3::{Digest, Sha3_512};
    use std::task::{Context, Poll, Waker};

    #[derive(Debug, PartialEq, Eq)]
    enum Event {
        Ready,
        Started(Bytes),
        Flush,
        Dropped,
    }
    struct TransportState {
        ready: bool,
        flush: bool,
        ready_waker: Option<Waker>,
        flush_waker: Option<Waker>,
    }
    struct Transport {
        state: Arc<Mutex<TransportState>>,
        events: mpsc::UnboundedSender<Event>,
    }
    struct Driver {
        state: Arc<Mutex<TransportState>>,
        events: mpsc::UnboundedReceiver<Event>,
    }
    fn transport(ready: bool, flush: bool) -> (Transport, Driver) {
        let state = Arc::new(Mutex::new(TransportState {
            ready,
            flush,
            ready_waker: None,
            flush_waker: None,
        }));
        let (tx, rx) = mpsc::unbounded_channel();
        (
            Transport {
                state: state.clone(),
                events: tx,
            },
            Driver { state, events: rx },
        )
    }
    impl Drop for Transport {
        fn drop(&mut self) {
            let _ = self.events.send(Event::Dropped);
        }
    }
    impl Sink<Message> for Transport {
        type Error = ();
        fn poll_ready(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), ()>> {
            let _ = self.events.send(Event::Ready);
            let mut state = self.state.lock().unwrap();
            if state.ready {
                Poll::Ready(Ok(()))
            } else {
                state.ready_waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
        fn start_send(self: Pin<&mut Self>, item: Message) -> Result<(), ()> {
            let Message::Binary(bytes) = item else {
                panic!("unexpected transport message")
            };
            self.events.send(Event::Started(bytes)).unwrap();
            Ok(())
        }
        fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), ()>> {
            let _ = self.events.send(Event::Flush);
            let mut state = self.state.lock().unwrap();
            if state.flush {
                Poll::Ready(Ok(()))
            } else {
                state.flush_waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
        fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
            Poll::Ready(Ok(()))
        }
    }
    impl Stream for Transport {
        type Item = ();

        fn poll_next(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            Poll::Pending
        }
    }
    impl Driver {
        fn ready(&self) {
            let mut state = self.state.lock().unwrap();
            state.ready = true;
            if let Some(waker) = state.ready_waker.take() {
                waker.wake();
            }
        }
        async fn event(&mut self) -> Event {
            tokio::time::timeout(Duration::from_secs(5), self.events.recv())
                .await
                .unwrap()
                .unwrap()
        }
        async fn started(&mut self) -> Bytes {
            loop {
                match self.event().await {
                    Event::Started(bytes) => return bytes,
                    Event::Dropped => panic!("transport dropped"),
                    _ => {}
                }
            }
        }
    }
    fn encode(outbound: &Outbound) -> Option<Message> {
        let bytes = match outbound {
            Outbound::Control(bytes) | Outbound::Clipboard { body: bytes, .. } => bytes.clone(),
        };
        Some(Message::Binary(bytes))
    }
    async fn backend() -> (Backend, usize) {
        let backend = Backend::open(
            "sqlite::memory:",
            Some(Bootstrap {
                username: "admin".into(),
                password: "secret".into(),
            }),
            Duration::from_secs(3600),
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
        (backend, user.login_id)
    }
    async fn connection(
        backend: &Backend,
        login: usize,
    ) -> (SocketHandle, mpsc::Receiver<Queued>, watch::Receiver<bool>) {
        let (handle, receiver, closed) = backend
            .open_socket(login)
            .await
            .unwrap()
            .unwrap()
            .into_parts();
        assert!(backend.connect_socket(&handle, true, None).await.unwrap());
        assert!(
            backend
                .subscribe_socket(&handle, "subscription".into())
                .await
                .unwrap()
        );
        (handle, receiver, closed)
    }

    #[tokio::test]
    async fn pending_upgrade_is_revoked_and_late_connect_cannot_reopen_it() {
        let (backend, login) = backend().await;
        let (handle, _receiver, mut closed) = backend
            .open_socket(login)
            .await
            .unwrap()
            .unwrap()
            .into_parts();
        backend.revoke_login(login).await.unwrap();
        closed.changed().await.unwrap();
        assert!(*closed.borrow());
        assert!(!backend.connect_socket(&handle, false, None).await.unwrap());
        assert!(backend.open_socket(login).await.unwrap().is_none());
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn revoke_target_cancels_pending_ready_without_network_progress() {
        let (backend, login) = backend().await;
        let (handle, receiver, closed) = connection(&backend, login).await;
        let (sink, mut driver) = transport(false, true);
        let writer = tokio::spawn(run_writer(
            backend.clone(),
            handle.clone(),
            receiver,
            closed,
            sink,
            encode,
        ));
        backend
            .queue_control(&handle, Bytes::from_static(b"pending"), false)
            .await
            .unwrap();
        assert_eq!(driver.event().await, Event::Ready);
        backend.revoke_login(login).await.unwrap();
        tokio::time::timeout(Duration::from_secs(1), writer)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(driver.event().await, Event::Dropped);
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn revoke_target_cancels_stuck_flush_after_admitted_start() {
        let (backend, login) = backend().await;
        let (handle, receiver, closed) = connection(&backend, login).await;
        let (sink, mut driver) = transport(true, false);
        let writer = tokio::spawn(run_writer(
            backend.clone(),
            handle.clone(),
            receiver,
            closed,
            sink,
            encode,
        ));
        backend
            .queue_control(&handle, Bytes::from_static(b"already admitted"), false)
            .await
            .unwrap();
        assert_eq!(driver.started().await, b"already admitted"[..]);
        assert_eq!(driver.event().await, Event::Flush);
        backend.revoke_login(login).await.unwrap();
        tokio::time::timeout(Duration::from_secs(1), writer)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(driver.event().await, Event::Dropped);
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn sender_revoke_drops_waiting_delivery_but_target_remains_usable() {
        let (backend, sender_login) = backend().await;
        let receiver_login = backend
            .authenticate(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: "admin".into(),
                password: hex::encode(Sha3_512::digest(b"secret")),
            })
            .await
            .unwrap()
            .unwrap()
            .login_id;
        let (sender, _sender_rx, _sender_closed) = connection(&backend, sender_login).await;
        let (target, receiver, closed) = connection(&backend, receiver_login).await;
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
            .publish_socket(&sender, Bytes::from_static(b"must be discarded"), None)
            .await
            .unwrap();
        assert_eq!(driver.event().await, Event::Ready);
        backend.revoke_login(sender_login).await.unwrap();
        backend
            .queue_control(&target, Bytes::from_static(b"barrier"), false)
            .await
            .unwrap();
        driver.ready();
        assert_eq!(driver.started().await, b"barrier"[..]);
        backend.disconnect_socket(&target).await.unwrap();
        writer.await.unwrap();
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn split_sink_keeps_admitted_frame_after_sender_revoke_but_drops_queued_frame() {
        let (backend, sender_login) = backend().await;
        let target_login = backend
            .authenticate(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: "admin".into(),
                password: hex::encode(Sha3_512::digest(b"secret")),
            })
            .await
            .unwrap()
            .unwrap()
            .login_id;
        let (sender, _sender_rx, _sender_closed) = connection(&backend, sender_login).await;
        let (target, receiver, closed) = connection(&backend, target_login).await;
        let target_closed = closed.clone();
        let (transport, mut driver) = transport(false, true);
        // Use the same split implementation as WebSocket::split. Its start_send
        // admits a slot before poll_flush asks the underlying sink to be ready.
        let (sink, stream) = transport.split();
        let writer = tokio::spawn(run_writer(
            backend.clone(),
            target.clone(),
            receiver,
            closed,
            sink,
            encode,
        ));
        assert!(
            backend
                .publish_socket(&sender, Bytes::from_static(b"admitted slot"), None)
                .await
                .unwrap()
        );
        assert_eq!(driver.event().await, Event::Ready);
        assert!(
            backend
                .publish_socket(&sender, Bytes::from_static(b"not yet admitted"), None)
                .await
                .unwrap()
        );
        backend.revoke_login(sender_login).await.unwrap();
        assert!(!*target_closed.borrow());
        assert!(
            backend
                .queue_control(&target, Bytes::from_static(b"target barrier"), false)
                .await
                .unwrap()
        );
        driver.ready();
        // The underlying transport accepts the old slot after revoke completes.
        // This is expressly allowed; the still-queued frame must not follow it.
        assert_eq!(driver.started().await, b"admitted slot"[..]);
        assert_eq!(driver.started().await, b"target barrier"[..]);
        backend.disconnect_socket(&target).await.unwrap();
        writer.await.unwrap();
        drop(stream);
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn ticket_cannot_start_after_revoke_even_when_reply_arrived_before_revoke() {
        let (backend, login) = backend().await;
        let (handle, _receiver, _closed) = connection(&backend, login).await;
        let ticket = backend
            .admit_write(&handle, Authorization::Control)
            .await
            .unwrap()
            .unwrap();
        backend.revoke_login(login).await.unwrap();
        assert!(
            ticket
                .start(|| panic!("stale ticket entered transport"))
                .is_none()
        );
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn aborting_writer_releases_payloads_and_owner_registration() {
        let (backend, login) = backend().await;
        let (handle, receiver, closed) = connection(&backend, login).await;
        let reader_handle = handle.clone();
        let id = handle.id();
        let (sink, mut driver) = transport(true, false);
        backend
            .queue_control(&handle, Bytes::from_static(b"held by flush"), false)
            .await
            .unwrap();
        let writer = tokio::spawn(run_writer(
            backend.clone(),
            handle,
            receiver,
            closed,
            sink,
            encode,
        ));
        assert_eq!(driver.started().await, b"held by flush"[..]);
        writer.abort();
        assert!(writer.await.unwrap_err().is_cancelled());
        // Writer drop submits disconnect despite the reader handle; this barrier is observable
        // through the real owner and does not rely on a scheduler sleep.
        assert!(backend.test_socket_absent(id).await);
        drop(reader_handle);
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn dropping_unpolled_writer_releases_registration_with_reader_alive() {
        let (backend, login) = backend().await;
        let (handle, receiver, closed) = connection(&backend, login).await;
        let reader_handle = handle.clone();
        let id = handle.id();
        let (sink, _driver) = transport(false, false);
        let writer = run_writer(backend.clone(), handle, receiver, closed, sink, encode);
        drop(writer); // Never polled or spawned; no timer/sweep can be required.
        assert!(backend.test_socket_absent(id).await);
        drop(reader_handle);
        backend.shutdown().await.unwrap();
    }

    #[test]
    fn revoke_reclaims_pending_and_connected_slots_before_writers_run() {
        for whole_user in [false, true] {
            let mut core = Core::new();
            core.register_login(UserId(1), AuthEventId(1));
            let mut network = Network::default();
            let sockets: Vec<_> = (0..MAX_USER_CONNECTIONS)
                .map(|i| {
                    let socket = network.open(0, 1).unwrap();
                    if i % 2 == 0 {
                        assert!(network.connect(&mut core, socket.id, false, None));
                    }
                    socket
                })
                .collect();
            assert!(network.open(0, 1).is_none());
            if whole_user {
                network.revoke_user(&mut core, 1);
            } else {
                network.revoke_login(&mut core, 0);
            }
            // No writer/lease has dropped. This is the next owner command's cleanup.
            network.reap_pending(&mut core);
            assert!(network.sockets.is_empty());
            assert!(network.by_connection.is_empty());
            assert!(network.pending_close.lock().unwrap().is_empty());
            let login = core.register_login(UserId(1), AuthEventId(2)).id.unwrap();
            assert!(network.open(login.0, 1).is_some());
            drop(sockets);
        }
    }

    #[test]
    fn socket_index_and_pending_close_cleanup_preserve_exact_identity() {
        let (mut core, mut network, sender, target) = core_network();
        let key = network.sockets[&target.id.0].key.unwrap();
        assert_eq!(network.socket_for(key).unwrap().0, target.id.0);
        assert!(network.socket_for(key.successor().unwrap()).is_none());
        network.pending_close.lock().unwrap().insert(target.id.0);
        network.reap_pending(&mut core);
        assert!(network.socket_for(key).is_none());
        assert_eq!(network.by_connection.len(), 1);
        assert!(network.pending_close.lock().unwrap().is_empty());
        network.disconnect(&mut core, sender.id);
        assert!(network.by_connection.is_empty());
    }

    #[test]
    fn late_close_notifications_cannot_remove_replacements_or_foreign_sockets() {
        for revoke in [false, true] {
            let (mut core, mut network, sender, target) = core_network();
            let old_key = network.sockets[&target.id.0].key.unwrap();
            let foreign_login = core.register_login(UserId(2), AuthEventId(2)).id.unwrap();
            let foreign = network.open(foreign_login.0, 2).unwrap();
            assert!(network.connect(&mut core, foreign.id, true, None));
            let foreign_key = network.sockets[&foreign.id.0].key.unwrap();
            if revoke {
                network.revoke_login(&mut core, 0);
                network.reap_pending(&mut core);
            } else {
                network.disconnect(&mut core, sender.id);
                network.disconnect(&mut core, target.id);
            }
            let login = core.register_login(UserId(1), AuthEventId(3)).id.unwrap();
            let replacement = network.open(login.0, 1).unwrap();
            assert!(network.connect(&mut core, replacement.id, true, None));
            assert!(network.subscribe(&mut core, replacement.id, "new".into()));
            let key = network.sockets[&replacement.id.0].key.unwrap();
            let ticket = network
                .admit(&core, replacement.id, Authorization::Control, deadline())
                .unwrap();
            // Drop callbacks for old handles/replies can arrive after reconnect.
            // A repeated old ID must not remove a new socket or even invalidate
            // an unrelated admission ticket by spuriously advancing the gate.
            network.pending_close.lock().unwrap().insert(sender.id.0);
            drop(sender);
            drop(target);
            network.reap_pending(&mut core);
            assert!(network.socket_for(old_key).is_none());
            assert_eq!(network.socket_for(key).unwrap().0, replacement.id.0);
            assert_eq!(network.socket_for(foreign_key).unwrap().0, foreign.id.0);
            assert_eq!(network.by_connection.len(), 2);
            assert_eq!(network.sockets.len(), 2);
            assert!(network.pending_close.lock().unwrap().is_empty());
            assert_eq!(ticket.start(|| true), Some(true));
        }
    }

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(3600)
    }

    fn core_network() -> (Core, Network, OpenedSocket, OpenedSocket) {
        let mut core = Core::default();
        core.register_login(UserId(1), AuthEventId(1));
        let mut network = Network::default();
        let sender = network.open(0, 1).unwrap();
        let target = network.open(0, 1).unwrap();
        assert!(network.connect(&mut core, sender.id, true, None));
        assert!(network.connect(&mut core, target.id, true, None));
        assert!(network.subscribe(&mut core, target.id, "first".into()));
        (core, network, sender, target)
    }

    #[test]
    fn queue_count_overflow_closes_only_slow_connection_and_releases_budget() {
        let (mut core, mut network, sender, target) = core_network();
        let mut fast = network.open(0, 1).unwrap();
        assert!(network.connect(&mut core, fast.id, true, None));
        assert!(network.subscribe(&mut core, fast.id, "fast".into()));
        for _ in 0..CONNECTION_MESSAGES {
            assert!(network.publish(&mut core, sender.id, Bytes::from_static(b"body"), None));
            drop(fast.receiver.try_recv().unwrap());
        }
        assert!(!*target.closed.borrow());
        assert!(network.publish(&mut core, sender.id, Bytes::from_static(b"overflow"), None));
        assert!(*target.closed.borrow());
        assert!(!*fast.closed.borrow());
        drop(fast.receiver.try_recv().unwrap());
        drop(target);
        assert_eq!(
            network.process.messages.available_permits(),
            PROCESS_MESSAGES
        );
        assert_eq!(network.process.bytes.available_permits(), PROCESS_BYTES);
    }

    #[test]
    fn bytes_budget_counts_in_flight_and_shared_buffers_conservatively() {
        let (mut core, mut network, sender, mut target) = core_network();
        let body = Bytes::from(vec![b'x'; CONNECTION_BYTES / 2]);
        assert!(network.publish(&mut core, sender.id, body.clone(), None));
        let pending_write = target.receiver.try_recv().unwrap();
        // Removing from the queue does not release its byte charge before flush.
        assert!(network.publish(&mut core, sender.id, body, None));
        assert!(*target.closed.borrow());
        drop(pending_write);
        drop(target);
        assert_eq!(network.process.bytes.available_permits(), PROCESS_BYTES);
    }

    #[test]
    fn internal_subscription_identity_prevents_pending_frame_revival() {
        let (mut core, mut network, sender, mut target) = core_network();
        network.publish(&mut core, sender.id, Bytes::from_static(b"old"), None);
        let old = target.receiver.try_recv().unwrap();
        assert!(
            network
                .admit(&core, target.id, old.authorization, deadline())
                .is_some()
        );
        network.unsubscribe(&mut core, target.id, "first");
        network.subscribe(&mut core, target.id, "first".into());
        assert!(
            network
                .admit(&core, target.id, old.authorization, deadline())
                .is_none()
        );
        network.publish(&mut core, sender.id, Bytes::from_static(b"new"), None);
        let new = target.receiver.try_recv().unwrap();
        assert!(
            network
                .admit(&core, target.id, new.authorization, deadline())
                .is_some()
        );
        let Outbound::Clipboard {
            body, message_id, ..
        } = new.outbound
        else {
            panic!()
        };
        assert_eq!(body, b"new"[..]);
        assert_eq!(message_id, 2);
    }

    #[test]
    fn stale_generation_effect_and_ticket_cannot_target_a_replacement() {
        let (mut core, mut network, sender, mut target) = core_network();
        network.publish(
            &mut core,
            sender.id,
            Bytes::from_static(b"old generation"),
            None,
        );
        let old = target.receiver.try_recv().unwrap();
        let ticket = network
            .admit(&core, target.id, old.authorization, deadline())
            .unwrap();
        network.disconnect(&mut core, target.id);
        let replacement = network.open(0, 1).unwrap();
        network.connect(&mut core, replacement.id, false, None);
        network.subscribe(&mut core, replacement.id, "first".into());
        assert!(
            network
                .admit(&core, replacement.id, old.authorization, deadline())
                .is_none()
        );
        assert!(
            ticket
                .start(|| panic!("old generation wrote bytes"))
                .is_none()
        );
    }

    #[test]
    fn multiple_subscriptions_share_immutable_body_with_distinct_ids() {
        let (mut core, mut network, sender, mut target) = core_network();
        network.subscribe(&mut core, target.id, "second".into());
        network.publish(&mut core, sender.id, Bytes::from_static(b"body"), None);
        let a = target.receiver.try_recv().unwrap();
        let b = target.receiver.try_recv().unwrap();
        let (
            Outbound::Clipboard {
                body: a,
                subscription: sa,
                message_id: ma,
                binary: false,
            },
            Outbound::Clipboard {
                body: b,
                subscription: sb,
                message_id: mb,
                binary: false,
            },
        ) = (a.outbound, b.outbound)
        else {
            panic!()
        };
        assert_eq!(a.as_ptr(), b.as_ptr());
        assert_ne!(sa, sb);
        assert_eq!(ma, mb);
    }

    #[tokio::test]
    async fn shutdown_seals_upgrades_and_closes_unconnected_and_connected_sockets() {
        let (backend, login) = backend().await;
        let (_pending, _pending_rx, pending_closed) = backend
            .open_socket(login)
            .await
            .unwrap()
            .unwrap()
            .into_parts();
        let (_connected, _connected_rx, connected_closed) = connection(&backend, login).await;
        backend.close_sockets().await.unwrap();
        assert!(*pending_closed.borrow());
        assert!(*connected_closed.borrow());
        assert!(backend.open_socket(login).await.unwrap().is_none());
        backend.shutdown().await.unwrap();
    }

    #[test]
    fn disconnected_inflight_bodies_keep_the_same_user_budget_after_reconnect() {
        let (mut core, mut network, sender, mut target) = core_network();
        network.publish(&mut core, sender.id, Bytes::from_static(b"retained"), None);
        let retained = target.receiver.try_recv().unwrap();
        let previous = network.users.get(&1).unwrap().bytes.clone();
        network.disconnect(&mut core, sender.id);
        network.disconnect(&mut core, target.id);
        assert_eq!(network.users.len(), 1);
        let replacement = network.open(0, 1).unwrap();
        assert!(Arc::ptr_eq(
            &previous,
            &network.sockets[&replacement.id.0].user_budget.bytes
        ));
        assert!(previous.available_permits() < USER_BYTES);
        drop(retained);
        drop(previous);
        network.disconnect(&mut core, replacement.id);
        assert!(network.users.is_empty());
    }

    #[test]
    fn aggregate_user_and_process_budgets_bound_distinct_connections() {
        let mut core = Core::default();
        let mut network = Network::default();
        core.register_login(UserId(1), AuthEventId(1));
        let mut sockets = Vec::new();
        // Four connection byte budgets share the sixteen-MiB user allowance.
        for _ in 0..4 {
            let socket = network.open(0, 1).unwrap();
            assert!(network.control(
                &mut core,
                socket.id,
                Bytes::from(vec![0; CONNECTION_BYTES]),
                false
            ));
            sockets.push(socket);
        }
        let excess = network.open(0, 1).unwrap();
        assert!(!network.control(&mut core, excess.id, Bytes::from_static(b"one byte"), false));
        assert!(*excess.closed.borrow());
        drop(sockets);
        network.reap(&mut core);
        assert_eq!(network.process.bytes.available_permits(), PROCESS_BYTES);

        let reservation = network.process.reserve(PROCESS_BYTES as u32).unwrap();
        let other = network.open(0, 1).unwrap();
        assert!(!network.control(&mut core, other.id, Bytes::from_static(b"one byte"), false));
        assert!(*other.closed.borrow());
        drop(reservation);
        assert_eq!(
            network.process.messages.available_permits(),
            PROCESS_MESSAGES
        );
    }

    #[tokio::test]
    async fn socket_handles_cannot_cross_backend_namespaces_with_matching_numbers() {
        let (first, first_login) = backend().await;
        let (second, second_login) = backend().await;
        let (first_socket, _rx1, _close1) = connection(&first, first_login).await;
        let (second_socket, _rx2, _close2) = connection(&second, second_login).await;
        assert_eq!(first_socket.id(), second_socket.id());
        assert!(matches!(
            second
                .publish_socket(&first_socket, Bytes::from_static(b"foreign"), None)
                .await,
            Err(crate::auth::Error::ForeignSocket)
        ));
        assert!(matches!(
            second.disconnect_socket(&first_socket).await,
            Err(crate::auth::Error::ForeignSocket)
        ));
        assert!(
            second
                .admit_write(&second_socket, Authorization::Control)
                .await
                .unwrap()
                .is_some()
        );
        first.shutdown().await.unwrap();
        second.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn queued_sender_expiry_is_checked_again_before_transport_admission() {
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
        let credentials = || Credentials {
            client_ip: "127.0.0.1".parse().unwrap(),
            username: "admin".into(),
            password: hex::encode(Sha3_512::digest(b"secret")),
        };
        let sender_login = backend
            .authenticate(credentials())
            .await
            .unwrap()
            .unwrap()
            .login_id;
        let target_login = backend
            .authenticate(credentials())
            .await
            .unwrap()
            .unwrap()
            .login_id;
        let (sender, _sender_rx, _sender_closed) = connection(&backend, sender_login).await;
        let (target, mut receiver, closed) = connection(&backend, target_login).await;
        backend
            .publish_socket(&sender, Bytes::from_static(b"expired sender"), None)
            .await
            .unwrap();
        let queued = receiver.recv().await.unwrap();
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(9)).await;
        assert!(backend.get_user(&target_login).await.unwrap().is_some());
        tokio::time::advance(Duration::from_secs(2)).await;
        assert!(
            backend
                .admit_write(&target, queued.authorization)
                .await
                .unwrap()
                .is_none()
        );
        assert!(!*closed.borrow());
        assert!(
            backend
                .admit_write(&target, Authorization::Control)
                .await
                .unwrap()
                .is_some()
        );
        tokio::time::resume();
        backend.shutdown().await.unwrap();
    }

    #[test]
    fn active_subscription_cap_preserves_duplicate_idempotence() {
        let (mut core, mut network, _sender, target) = core_network();
        for id in 1..MAX_SUBSCRIPTIONS {
            assert!(network.subscribe(&mut core, target.id, id.to_string()));
        }
        assert!(network.subscribe(&mut core, target.id, "first".into()));
        assert!(!network.subscribe(&mut core, target.id, "over cap".into()));
        assert!(network.unsubscribe(&mut core, target.id, "first"));
        assert!(network.subscribe(&mut core, target.id, "first".into()));
    }

    #[test]
    fn aggregate_message_caps_apply_even_for_empty_control_frames() {
        let mut core = Core::default();
        core.register_login(UserId(1), AuthEventId(1));
        let mut network = Network::default();
        let mut sockets = Vec::new();
        for _ in 0..USER_MESSAGES / CONNECTION_MESSAGES {
            let socket = network.open(0, 1).unwrap();
            for _ in 0..CONNECTION_MESSAGES {
                assert!(network.control(&mut core, socket.id, Bytes::new(), false));
            }
            sockets.push(socket);
        }
        let extra = network.open(0, 1).unwrap();
        assert!(!network.control(&mut core, extra.id, Bytes::new(), false));
        drop(sockets);
        network.reap(&mut core);
        assert_eq!(
            network.process.messages.available_permits(),
            PROCESS_MESSAGES
        );
        let reserve = network
            .process
            .messages
            .clone()
            .try_acquire_many_owned(PROCESS_MESSAGES as u32)
            .unwrap();
        let extra = network.open(0, 1).unwrap();
        assert!(!network.control(&mut core, extra.id, Bytes::new(), false));
        drop(reserve);
        assert_eq!(
            network.process.messages.available_permits(),
            PROCESS_MESSAGES
        );
    }

    #[tokio::test]
    async fn ticket_created_before_expiry_cannot_start_after_its_deadline() {
        let (mut core, mut network, sender, mut target) = core_network();
        network.publish(
            &mut core,
            sender.id,
            Bytes::from_static(b"late start"),
            None,
        );
        let queued = target.receiver.try_recv().unwrap();
        tokio::time::pause();
        let expires_at = Instant::now() + Duration::from_secs(1);
        let ticket = network
            .admit(&core, target.id, queued.authorization, expires_at)
            .unwrap();
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(
            ticket
                .start(|| panic!("expired ticket wrote bytes"))
                .is_none()
        );
    }

    #[tokio::test]
    async fn websocket_heartbeat_and_send_do_not_renew_http_login_deadline() {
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
        let login = backend
            .authenticate(Credentials {
                client_ip: "127.0.0.1".parse().unwrap(),
                username: "admin".into(),
                password: hex::encode(Sha3_512::digest(b"secret")),
            })
            .await
            .unwrap()
            .unwrap()
            .login_id;
        let (handle, receiver, closed) = connection(&backend, login).await;
        let observe_closed = closed.clone();
        let (sink, mut driver) = transport(true, true);
        let writer = tokio::spawn(run_writer(
            backend.clone(),
            handle.clone(),
            receiver,
            closed,
            sink,
            encode,
        ));
        tokio::time::pause();
        for _ in 0..3 {
            tokio::time::advance(Duration::from_secs(3)).await;
            assert!(
                backend
                    .publish_socket(&handle, Bytes::from_static(b"outgoing clipboard"), None)
                    .await
                    .unwrap()
            );
            assert!(
                backend
                    .queue_control(&handle, Bytes::from_static(b"\n"), false)
                    .await
                    .unwrap()
            );
            assert_eq!(driver.started().await, b"\n"[..]);
        }
        tokio::time::advance(Duration::from_secs(2)).await;
        assert!(
            !backend
                .publish_socket(&handle, Bytes::from_static(b"expired clipboard"), None)
                .await
                .unwrap()
        );
        assert!(*observe_closed.borrow());
        assert!(backend.get_user(&login).await.unwrap().is_none());
        writer.await.unwrap();
        tokio::time::resume();
        backend.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn stalled_writer_does_not_block_real_delivery_to_fast_writer() {
        let (backend, login) = backend().await;
        let (sender, _sender_rx, _sender_closed) = connection(&backend, login).await;
        let (slow, slow_rx, slow_closed) = connection(&backend, login).await;
        let slow_observe = slow_closed.clone();
        let (fast, fast_rx, fast_closed) = connection(&backend, login).await;
        let fast_observe = fast_closed.clone();
        let (slow_sink, mut slow_driver) = transport(false, true);
        let (fast_sink, mut fast_driver) = transport(true, true);
        let slow_writer = tokio::spawn(run_writer(
            backend.clone(),
            slow,
            slow_rx,
            slow_closed,
            slow_sink,
            encode,
        ));
        let fast_writer = tokio::spawn(run_writer(
            backend.clone(),
            fast.clone(),
            fast_rx,
            fast_closed,
            fast_sink,
            encode,
        ));
        for index in 0..=CONNECTION_MESSAGES {
            let body = Bytes::from(format!("clipboard-{index}"));
            assert!(
                backend
                    .publish_socket(&sender, body.clone(), None)
                    .await
                    .unwrap()
            );
            if index == 0 {
                assert_eq!(slow_driver.event().await, Event::Ready);
            }
            // This observes start_send in the real fast run_writer after its
            // owner admission check, not merely an item removed from a queue.
            assert_eq!(fast_driver.started().await, body);
        }
        assert!(*slow_observe.borrow());
        assert!(!*fast_observe.borrow());
        tokio::time::timeout(Duration::from_secs(1), slow_writer)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(slow_driver.event().await, Event::Dropped);
        assert!(
            backend
                .publish_socket(&sender, Bytes::from_static(b"after overflow"), None)
                .await
                .unwrap()
        );
        assert_eq!(fast_driver.started().await, b"after overflow"[..]);
        backend.disconnect_socket(&fast).await.unwrap();
        fast_writer.await.unwrap();
        backend.shutdown().await.unwrap();
    }

    include!("delivery_extended_tests.rs");
    include!("delivery_account_session_tests.rs");
}
