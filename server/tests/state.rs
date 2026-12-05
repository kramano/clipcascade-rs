//! Stateful tests use an independent map/set model, never the production
//! selector, its spec predicates, or a second copy of the vector transitions.
use clipcascade_server::state::*;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

type Key = (usize, u64);
type Sub = (Key, u64);

fn key(id: usize, generation: u64) -> ConnectionKey {
    ConnectionKey {
        id: ConnectionId(id),
        generation: Generation(generation),
    }
}

fn plain(key: ConnectionKey) -> Key {
    (key.id.0, key.generation.0)
}

#[derive(Clone, Debug)]
struct ModelLogin {
    user: u64,
    event: u64,
    valid: bool,
}

#[derive(Clone, Debug)]
struct ModelConnection {
    login: usize,
    generation: u64,
    open: bool,
    no_echo: bool,
    limit: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ObservedEffect {
    Close(Key),
    Deliver {
        sender: Key,
        sender_login: usize,
        target: Key,
        target_login: usize,
        message: u64,
        size: Option<u64>,
    },
}

fn observe(effect: &Effect) -> ObservedEffect {
    match effect {
        Effect::Close(connection) => ObservedEffect::Close(plain(*connection)),
        Effect::Deliver(d) => ObservedEffect::Deliver {
            sender: plain(d.sender),
            sender_login: d.sender_login.0,
            target: plain(d.target),
            target_login: d.target_login.0,
            message: d.message.0,
            size: d.content_size,
        },
    }
}

#[derive(Default)]
struct Model {
    logins: BTreeMap<usize, ModelLogin>,
    auth_events: BTreeMap<u64, usize>,
    connections: BTreeMap<usize, ModelConnection>,
    // History prevents reuse of a subscription id within one generation.
    known_subscriptions: BTreeSet<Sub>,
    active_subscriptions: BTreeSet<Sub>,
}

impl Model {
    fn register(&mut self, user: u64, event: u64) -> (Status, Option<usize>) {
        if let Some(&id) = self.auth_events.get(&event) {
            return if self.logins[&id].user == user {
                (Status::Duplicate, Some(id))
            } else {
                (Status::Conflict, None)
            };
        }
        let id = self.logins.len();
        self.logins.insert(
            id,
            ModelLogin {
                user,
                event,
                valid: true,
            },
        );
        self.auth_events.insert(event, id);
        (Status::Applied, Some(id))
    }

    fn current(&self, (id, generation): Key) -> Status {
        let Some(c) = self.connections.get(&id) else {
            return Status::Missing;
        };
        if c.generation != generation {
            Status::Stale
        } else if !self.logins[&c.login].valid {
            Status::Revoked
        } else if !c.open {
            Status::Closed
        } else {
            Status::Applied
        }
    }

    fn connect(
        &mut self,
        login: usize,
        connection: Key,
        no_echo: bool,
        limit: Option<u64>,
    ) -> (Status, Vec<ObservedEffect>) {
        let Some(l) = self.logins.get(&login) else {
            return (Status::Missing, vec![]);
        };
        if !l.valid {
            return (Status::Revoked, vec![]);
        }
        let (id, generation) = connection;
        let effects = match self.connections.get(&id) {
            Some(c) if c.login != login => return (Status::Conflict, vec![]),
            Some(c) if generation < c.generation => return (Status::Stale, vec![]),
            Some(c) if generation == c.generation => return (Status::Duplicate, vec![]),
            Some(c) if c.open => vec![ObservedEffect::Close((id, c.generation))],
            Some(_) => vec![],
            None if id != self.connections.len() => return (Status::Missing, vec![]),
            None => vec![],
        };
        self.connections.insert(
            id,
            ModelConnection {
                login,
                generation,
                open: true,
                no_echo,
                limit,
            },
        );
        (Status::Applied, effects)
    }

    fn subscribe(&mut self, connection: Key, id: u64) -> Status {
        let status = self.current(connection);
        if status != Status::Applied {
            return status;
        }
        let sub = (connection, id);
        if !self.known_subscriptions.insert(sub) {
            return Status::Duplicate;
        }
        self.active_subscriptions.insert(sub);
        Status::Applied
    }

    fn unsubscribe(&mut self, connection: Key, id: u64) -> Status {
        let status = self.current(connection);
        if status != Status::Applied {
            return status;
        }
        let sub = (connection, id);
        if !self.known_subscriptions.contains(&sub) {
            Status::Missing
        } else if self.active_subscriptions.remove(&sub) {
            Status::Applied
        } else {
            Status::Duplicate
        }
    }

    fn disconnect(&mut self, connection: Key) -> (Status, Vec<ObservedEffect>) {
        match self.current(connection) {
            Status::Applied => {
                self.connections.get_mut(&connection.0).unwrap().open = false;
                (Status::Applied, vec![ObservedEffect::Close(connection)])
            }
            Status::Closed => (Status::Duplicate, vec![]),
            status => (status, vec![]),
        }
    }

    fn revoke(&mut self, ids: BTreeSet<usize>) -> Vec<ObservedEffect> {
        for id in &ids {
            self.logins.get_mut(id).unwrap().valid = false;
        }
        let mut effects = vec![];
        for (&id, c) in &mut self.connections {
            if ids.contains(&c.login) && c.open {
                c.open = false;
                effects.push(ObservedEffect::Close((id, c.generation)));
            }
        }
        effects
    }

    fn revoke_login(&mut self, id: usize) -> (Status, Vec<ObservedEffect>) {
        match self.logins.get(&id) {
            None => (Status::Missing, vec![]),
            Some(l) if !l.valid => (Status::Duplicate, vec![]),
            Some(_) => (Status::Applied, self.revoke(BTreeSet::from([id]))),
        }
    }

    fn revoke_user(&mut self, user: u64) -> (Status, Vec<ObservedEffect>) {
        let ids: BTreeSet<_> = self
            .logins
            .iter()
            .filter_map(|(&id, l)| (l.user == user && l.valid).then_some(id))
            .collect();
        if ids.is_empty() {
            (Status::Duplicate, vec![])
        } else {
            (Status::Applied, self.revoke(ids))
        }
    }

    fn recipients(&self, sender: Key, size: Option<u64>) -> BTreeSet<Key> {
        if self.current(sender) != Status::Applied {
            return BTreeSet::new();
        }
        let source = &self.connections[&sender.0];
        let source_user = self.logins[&source.login].user;
        let live: BTreeSet<_> = self
            .connections
            .iter()
            .filter_map(|(&id, c)| {
                let k = (id, c.generation);
                (self.current(k) == Status::Applied && self.logins[&c.login].user == source_user)
                    .then_some(k)
            })
            .collect();
        let ready: BTreeSet<_> = self.active_subscriptions.iter().map(|&(k, _)| k).collect();
        let mut result: BTreeSet<_> = live.intersection(&ready).copied().collect();
        if source.no_echo {
            result.remove(&sender);
        }
        if let Some(size) = size {
            let over_limit: BTreeSet<_> = self
                .connections
                .iter()
                .filter_map(|(&id, c)| {
                    c.limit
                        .filter(|&limit| limit < size)
                        .map(|_| (id, c.generation))
                })
                .collect();
            result = result
                .difference(
                    &over_limit
                        .difference(&BTreeSet::from([sender]))
                        .copied()
                        .collect(),
                )
                .copied()
                .collect();
        }
        result
    }

    fn publish(&self, sender: Key, message: u64, size: Option<u64>) -> Vec<ObservedEffect> {
        self.recipients(sender, size)
            .into_iter()
            .map(|target| ObservedEffect::Deliver {
                sender,
                sender_login: self.connections[&sender.0].login,
                target,
                target_login: self.connections[&target.0].login,
                message,
                size,
            })
            .collect()
    }

    fn is_current(&self, delivery: &Delivery) -> bool {
        let sender = plain(delivery.sender);
        let target = plain(delivery.target);
        self.connections
            .get(&sender.0)
            .is_some_and(|c| c.login == delivery.sender_login.0)
            && self
                .connections
                .get(&target.0)
                .is_some_and(|c| c.login == delivery.target_login.0)
            && self
                .recipients(sender, delivery.content_size)
                .contains(&target)
    }

    fn compare_state(&self, core: &Core) {
        assert_eq!(core.logins().len(), self.logins.len());
        for (id, actual) in core.logins().iter().enumerate() {
            let expected = &self.logins[&id];
            assert_eq!(
                (actual.user.0, actual.event.0, actual.valid),
                (expected.user, expected.event, expected.valid)
            );
        }
        assert_eq!(core.connections().len(), self.connections.len());
        assert_eq!(core.next_connection_id().0, self.connections.len());
        for (id, actual) in core.connections().iter().enumerate() {
            let expected = &self.connections[&id];
            assert_eq!(
                (
                    actual.login.0,
                    actual.user.0,
                    actual.generation.0,
                    actual.open,
                    actual.no_self_echo,
                    actual.receive_limit
                ),
                (
                    expected.login,
                    self.logins[&expected.login].user,
                    expected.generation,
                    expected.open,
                    expected.no_echo,
                    expected.limit
                )
            );
        }
        let actual_history: BTreeSet<_> = core
            .subscriptions()
            .iter()
            .map(|s| (plain(s.connection), s.id.0))
            .collect();
        let actual_active: BTreeSet<_> = core
            .subscriptions()
            .iter()
            .filter(|s| s.active)
            .map(|s| (plain(s.connection), s.id.0))
            .collect();
        assert_eq!(
            actual_history.len(),
            core.subscriptions().len(),
            "duplicate subscription identity"
        );
        assert_eq!(actual_history, self.known_subscriptions);
        assert_eq!(actual_active, self.active_subscriptions);
    }
}

#[derive(Debug, Clone)]
enum Command {
    Register(u64, u64),
    Connect(usize, Key, bool, Option<u64>),
    Subscribe(Key, u64),
    Unsubscribe(Key, u64),
    Disconnect(Key),
    RevokeLogin(usize),
    RevokeUser(u64),
    Publish(Key, u64, Option<u64>),
}

struct Harness {
    core: Core,
    model: Model,
    deliveries: Vec<Delivery>,
}

impl Harness {
    fn new() -> Self {
        Self {
            core: Core::new(),
            model: Model::default(),
            deliveries: vec![],
        }
    }

    fn run(&mut self, command: Command) -> Vec<ObservedEffect> {
        let previous_deliveries = self.deliveries.len();
        let changes_state = !matches!(command, Command::Publish(..));
        let (actual, expected) = match command {
            Command::Register(user, event) => {
                let actual = self.core.register_login(UserId(user), AuthEventId(event));
                let expected = self.model.register(user, event);
                assert_eq!((actual.status, actual.id.map(|id| id.0)), expected);
                (vec![], vec![])
            }
            Command::Connect(login, k, echo, limit) => {
                let expected = self.model.connect(login, k, echo, limit);
                let actual = self
                    .core
                    .connect(LoginId(login), key(k.0, k.1), echo, limit);
                assert_eq!(actual.status, expected.0);
                (actual.effects, expected.1)
            }
            Command::Subscribe(k, id) => {
                let actual = self.core.subscribe(key(k.0, k.1), SubscriptionId(id));
                assert_eq!(actual.status, self.model.subscribe(k, id));
                (actual.effects, vec![])
            }
            Command::Unsubscribe(k, id) => {
                let actual = self.core.unsubscribe(key(k.0, k.1), SubscriptionId(id));
                assert_eq!(actual.status, self.model.unsubscribe(k, id));
                (actual.effects, vec![])
            }
            Command::Disconnect(k) => {
                let actual = self.core.disconnect(key(k.0, k.1));
                let expected = self.model.disconnect(k);
                assert_eq!(actual.status, expected.0);
                (actual.effects, expected.1)
            }
            Command::RevokeLogin(id) => {
                let actual = self.core.revoke_login(LoginId(id));
                let expected = self.model.revoke_login(id);
                assert_eq!(actual.status, expected.0);
                (actual.effects, expected.1)
            }
            Command::RevokeUser(user) => {
                let actual = self.core.revoke_user(UserId(user));
                let expected = self.model.revoke_user(user);
                assert_eq!(actual.status, expected.0);
                (actual.effects, expected.1)
            }
            Command::Publish(k, message, size) => (
                self.core.publish(key(k.0, k.1), MessageId(message), size),
                self.model.publish(k, message, size),
            ),
        };
        let mut observed: Vec<_> = actual.iter().map(observe).collect();
        observed.sort();
        let unique: BTreeSet<_> = observed.iter().collect();
        assert_eq!(unique.len(), observed.len(), "duplicate effects");
        let mut expected = expected;
        expected.sort();
        assert_eq!(observed, expected, "command: {command:?}");
        self.model.compare_state(&self.core);
        for effect in actual {
            if let Effect::Deliver(d) = effect {
                self.deliveries.push(d);
            }
        }
        // Check every previously emitted delivery after every transition.
        // Publish is read-only, so only its new effects need another check.
        let from = if changes_state {
            0
        } else {
            previous_deliveries
        };
        for delivery in &self.deliveries[from..] {
            assert_eq!(
                self.core.delivery_is_current(delivery),
                self.model.is_current(delivery),
                "freshness after {command:?}: {delivery:?}"
            );
        }
        observed
    }
}

fn targets(effects: &[ObservedEffect]) -> Vec<Key> {
    effects
        .iter()
        .filter_map(|e| match e {
            ObservedEffect::Deliver { target, .. } => Some(*target),
            ObservedEffect::Close(_) => None,
        })
        .collect()
}

fn populated() -> Harness {
    let mut h = Harness::new();
    for command in [
        Command::Register(10, 100),
        Command::Register(10, 101),
        Command::Register(20, 102),
        Command::Connect(0, (0, 0), false, Some(0)),
        Command::Connect(0, (1, 0), false, Some(3)),
        Command::Connect(1, (2, 0), true, Some(4)),
        Command::Connect(2, (3, 0), false, None),
        Command::Subscribe((0, 0), 1),
        Command::Subscribe((1, 0), 1),
        Command::Subscribe((2, 0), 1),
        Command::Subscribe((3, 0), 1),
    ] {
        h.run(command);
    }
    h
}

#[test]
fn empty_state_and_full_width_authentication_identifiers() {
    let mut h = Harness::new();
    h.model.compare_state(&h.core);
    for command in [
        Command::Publish((0, 0), 0, None),
        Command::Connect(0, (0, 0), false, None),
        Command::Subscribe((0, 0), 0),
        Command::Unsubscribe((0, 0), 0),
        Command::Disconnect((0, 0)),
        Command::RevokeLogin(0),
        Command::RevokeUser(0),
        Command::Register(u64::MAX, u64::MAX),
        Command::Register(u64::MAX, u64::MAX),
        Command::Register(0, u64::MAX),
        Command::Connect(0, (0, u64::MAX), false, Some(u64::MAX)),
        Command::Subscribe((0, u64::MAX), u64::MAX),
    ] {
        h.run(command);
    }
    assert_eq!(
        targets(&h.run(Command::Publish((0, u64::MAX), u64::MAX, Some(u64::MAX)))),
        [(0, u64::MAX)]
    );
}

#[test]
fn login_ownership_multiple_subscriptions_and_legacy_limits() {
    let mut h = populated();
    h.run(Command::Subscribe((2, 0), 2));
    assert_eq!(
        targets(&h.run(Command::Publish((0, 0), 1, Some(4)))),
        [(0, 0), (2, 0)]
    );
    assert_eq!(
        targets(&h.run(Command::Publish((2, 0), 2, None))),
        [(0, 0), (1, 0)]
    );
    h.run(Command::Unsubscribe((2, 0), 1));
    assert_eq!(
        targets(&h.run(Command::Publish((0, 0), 3, Some(4)))),
        [(0, 0), (2, 0)]
    );
    h.run(Command::Unsubscribe((2, 0), 2));
    assert_eq!(
        targets(&h.run(Command::Publish((0, 0), 4, Some(4)))),
        [(0, 0)]
    );
    h.run(Command::Subscribe((2, 0), 1)); // An old subscription cannot resurrect.
    assert_eq!(
        targets(&h.run(Command::Publish((0, 0), 5, Some(4)))),
        [(0, 0)]
    );
    h.run(Command::Subscribe((2, 0), 3));
    assert_eq!(
        targets(&h.run(Command::Publish((0, 0), 6, Some(4)))),
        [(0, 0), (2, 0)]
    );
    h.run(Command::Unsubscribe((0, 0), 1));
    // A live publisher needs no receiving subscription; only its echo disappears.
    assert_eq!(
        targets(&h.run(Command::Publish((0, 0), 7, Some(4)))),
        [(2, 0)]
    );
}

#[test]
fn reconnect_late_events_duplicate_connect_and_terminal_generation() {
    let mut h = populated();
    h.run(Command::Publish((0, 0), 1, None));
    assert_eq!(
        h.run(Command::Connect(1, (2, 1), false, None)),
        [ObservedEffect::Close((2, 0))]
    );
    for command in [
        Command::Disconnect((2, 0)),
        Command::Subscribe((2, 0), 2),
        Command::Unsubscribe((2, 0), 1),
        Command::Connect(1, (2, 0), true, Some(0)),
        Command::Publish((2, 0), 2, None),
    ] {
        h.run(command);
    }
    h.run(Command::Subscribe((2, 1), 1));
    h.run(Command::Connect(1, (2, 1), true, Some(0))); // Options stay frozen.
    assert_eq!(
        targets(&h.run(Command::Publish((2, 1), 3, Some(4)))),
        [(2, 1)]
    );
    h.run(Command::Disconnect((2, 1)));
    h.run(Command::Disconnect((2, 1)));
    h.run(Command::Connect(1, (2, 1), false, None)); // Duplicate cannot reopen.
    assert!(h.run(Command::Publish((2, 1), 4, None)).is_empty());
    h.run(Command::Connect(1, (2, u64::MAX), false, None));
    h.run(Command::Subscribe((2, u64::MAX), u64::MAX));
    assert_eq!(key(2, u64::MAX).successor(), None);
    assert_eq!(key(2, u64::MAX - 1).successor(), Some(key(2, u64::MAX)));
    h.run(Command::Disconnect((2, u64::MAX)));
    h.run(Command::Connect(1, (2, u64::MAX), false, None));
    assert!(h.run(Command::Publish((2, u64::MAX), 5, None)).is_empty());
}

#[test]
fn logout_all_does_not_resurrect_old_auth_events_and_allows_new_authentication() {
    let mut h = populated();
    h.run(Command::Publish((0, 0), 1, None));
    assert_eq!(
        h.run(Command::RevokeLogin(0)),
        [ObservedEffect::Close((0, 0)), ObservedEffect::Close((1, 0))]
    );
    h.run(Command::Register(10, 100));
    h.run(Command::Register(20, 100)); // Event collision across users.
    h.run(Command::Connect(0, (0, 1), false, None));
    assert!(h.run(Command::Publish((0, 0), 2, None)).is_empty());
    h.run(Command::RevokeLogin(0));
    assert_eq!(
        h.run(Command::RevokeUser(10)),
        [ObservedEffect::Close((2, 0))]
    );
    h.run(Command::RevokeUser(10));
    h.run(Command::Register(10, 101));
    h.run(Command::Connect(1, (4, 0), false, None));
    assert_eq!(targets(&h.run(Command::Publish((3, 0), 3, None))), [(3, 0)]);
    h.run(Command::Register(10, 103));
    h.run(Command::Connect(3, (4, 0), false, None));
    h.run(Command::Subscribe((4, 0), 1));
    assert_eq!(targets(&h.run(Command::Publish((4, 0), 4, None))), [(4, 0)]);
}

#[test]
fn stale_effects_recheck_both_endpoints_and_current_readiness() {
    let mut h = populated();
    h.run(Command::Publish((0, 0), 1, Some(4)));
    let saved = h
        .deliveries
        .iter()
        .find(|d| d.target.id.0 == 2)
        .unwrap()
        .clone();
    assert!(h.core.delivery_is_current(&saved));
    h.run(Command::Unsubscribe((2, 0), 1));
    assert!(!h.core.delivery_is_current(&saved));
    h.run(Command::Subscribe((2, 0), 2));
    assert!(h.core.delivery_is_current(&saved)); // Deliberate readiness semantics.
    let mut forged = saved.clone();
    forged.target_login = LoginId(0);
    assert!(!h.core.delivery_is_current(&forged));
    forged = saved.clone();
    forged.sender_login = LoginId(1);
    assert!(!h.core.delivery_is_current(&forged));
    h.run(Command::Disconnect((0, 0)));
    assert!(!h.core.delivery_is_current(&saved));
    h.run(Command::Connect(0, (0, 1), false, None));
    h.run(Command::Subscribe((0, 1), 1));
    assert!(!h.core.delivery_is_current(&saved));
}

#[test]
fn missing_conflicting_and_future_commands_are_explicit_noops() {
    let mut h = populated();
    for command in [
        Command::RevokeLogin(usize::MAX),
        Command::RevokeUser(u64::MAX),
        Command::Connect(usize::MAX, (4, 0), false, None),
        Command::Connect(0, (usize::MAX, 0), false, None),
        Command::Connect(1, (0, 1), false, None),
        Command::Subscribe((usize::MAX, 0), 1),
        Command::Unsubscribe((0, 0), u64::MAX),
        Command::Subscribe((0, 1), 1),
        Command::Unsubscribe((0, 1), 1),
        Command::Disconnect((0, 1)),
        Command::Publish((0, 1), 0, None),
    ] {
        h.run(command);
    }
    h.run(Command::Disconnect((0, 0)));
    h.run(Command::Subscribe((0, 0), 2));
    h.run(Command::Unsubscribe((0, 0), 1));
    h.run(Command::RevokeLogin(0));
    h.run(Command::Disconnect((0, 0)));
}

fn size_strategy() -> impl Strategy<Value = Option<u64>> {
    prop_oneof![
        Just(None),
        (0_u64..8).prop_map(Some),
        Just(Some(u64::MAX)),
        Just(Some((1_u64 << 53) - 1))
    ]
}

// Current/older/newer handles are resolved against the independent model so
// generated sequences keep exercising useful transitions after reconnects.
#[derive(Clone, Debug)]
struct Generated {
    action: u8,
    slot: usize,
    generation_kind: u8,
    login: usize,
    user: u64,
    event: u64,
    subscription: u64,
    no_echo: bool,
    size: Option<u64>,
}

fn command_strategy() -> impl Strategy<Value = Generated> {
    (
        0_u8..10,
        0_usize..9,
        0_u8..5,
        0_usize..9,
        10_u64..14,
        100_u64..115,
        0_u64..5,
        any::<bool>(),
        size_strategy(),
    )
        .prop_map(
            |(action, slot, generation_kind, login, user, event, subscription, no_echo, size)| {
                Generated {
                    action,
                    slot,
                    generation_kind,
                    login,
                    user,
                    event,
                    subscription,
                    no_echo,
                    size,
                }
            },
        )
}

impl Generated {
    fn resolve(&self, model: &Model, message: u64) -> Command {
        let current = model
            .connections
            .get(&self.slot)
            .map_or(0, |c| c.generation);
        let generation = match self.generation_kind {
            0 | 1 => current,
            2 => current.saturating_add(1),
            3 => current.saturating_sub(1),
            _ => u64::MAX,
        };
        let connection = (self.slot, generation);
        match self.action {
            0 => Command::Register(self.user, self.event),
            1 | 2 => Command::Connect(self.login, connection, self.no_echo, self.size),
            3 | 4 => Command::Subscribe(connection, self.subscription),
            5 => Command::Unsubscribe(connection, self.subscription),
            6 => Command::Disconnect(connection),
            7 => Command::RevokeLogin(self.login),
            8 => Command::RevokeUser(self.user),
            _ => Command::Publish(connection, message, self.size),
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn command_sequences_match_independent_map_set_model(
        commands in prop::collection::vec(command_strategy(), 1..160),
    ) {
        let mut h = populated();
        // Retain effects before mutations, including before any revocation.
        h.run(Command::Publish((0, 0), u64::MAX, None));
        for (index, generated) in commands.into_iter().enumerate() {
            let command = generated.resolve(&h.model, index as u64);
            h.run(command);
            // Every state is observed by valid and stale senders, so a random
            // sequence need not happen to draw Publish to expose routing bugs.
            for slot in 0..h.model.connections.len() {
                let generation = h.model.connections[&slot].generation;
                h.run(Command::Publish((slot, generation), index as u64, generated.size));
                if generation > 0 {
                    h.run(Command::Publish((slot, generation - 1), index as u64, generated.size));
                }
            }
        }
    }
}
