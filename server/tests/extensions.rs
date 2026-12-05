//! Independent set/map oracle for extended routing and lifecycle sequences.
//! It never calls production predicates/selectors to calculate expectations.
use clipcascade_server::state::*;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

type Key = (usize, u64);
fn key(k: Key) -> ConnectionKey {
    ConnectionKey {
        id: ConnectionId(k.0),
        generation: Generation(k.1),
    }
}
fn plain(k: ConnectionKey) -> Key {
    (k.id.0, k.generation.0)
}

#[derive(Clone, Debug)]
struct Peer {
    login: usize,
    generation: u64,
    open: bool,
    binary: bool,
    updates: bool,
    no_echo: bool,
    limit: Option<u64>,
}

#[derive(Default)]
struct Oracle {
    logins: BTreeMap<usize, (u64, bool)>,
    peers: BTreeMap<usize, Peer>,
    subscriptions: BTreeMap<(Key, u64), bool>,
}

impl Oracle {
    fn live(&self, k: Key) -> bool {
        self.peers
            .get(&k.0)
            .is_some_and(|p| p.generation == k.1 && p.open && self.logins[&p.login].1)
    }
    fn ready(&self) -> BTreeSet<Key> {
        self.subscriptions
            .iter()
            .filter(|(_, active)| **active)
            .map(|(&(k, _), _)| k)
            .collect()
    }
    fn visible(&self, user: u64, updates_only: bool) -> BTreeSet<Key> {
        let live: BTreeSet<_> = self
            .peers
            .iter()
            .filter_map(|(&id, p)| {
                let k = (id, p.generation);
                (self.live(k) && self.logins[&p.login].0 == user && (!updates_only || p.updates))
                    .then_some(k)
            })
            .collect();
        live.intersection(&self.ready()).copied().collect()
    }
    fn recipients(
        &self,
        sender: Key,
        size: Option<u64>,
        targets: Option<&[Key]>,
        binary: bool,
    ) -> BTreeSet<Key> {
        if binary && size.is_none() {
            return BTreeSet::new();
        }
        if !self.live(sender) {
            return BTreeSet::new();
        }
        let from = &self.peers[&sender.0];
        if targets.is_some() && !from.binary {
            return BTreeSet::new();
        }
        let mut allowed = self.visible(self.logins[&from.login].0, false);
        if let Some(requested) = targets {
            allowed = allowed
                .intersection(&requested.iter().copied().collect())
                .copied()
                .collect();
        }
        if from.no_echo || binary {
            allowed.remove(&sender);
        }
        if binary {
            let capable: BTreeSet<_> = self
                .peers
                .iter()
                .filter_map(|(&id, p)| p.binary.then_some((id, p.generation)))
                .collect();
            allowed = allowed.intersection(&capable).copied().collect();
        }
        if let Some(size) = size {
            let too_small: BTreeSet<_> = self
                .peers
                .iter()
                .filter_map(|(&id, p)| {
                    let k = (id, p.generation);
                    (k != sender && p.limit.is_some_and(|limit| size > limit)).then_some(k)
                })
                .collect();
            allowed = allowed.difference(&too_small).copied().collect();
        }
        allowed
    }
    fn effect_current(&self, d: &Delivery) -> bool {
        let sender = plain(d.sender);
        let target = plain(d.target);
        if !self
            .peers
            .get(&sender.0)
            .is_some_and(|p| p.login == d.sender_login.0)
            || !self
                .peers
                .get(&target.0)
                .is_some_and(|p| p.login == d.target_login.0)
        {
            return false;
        }
        let target_one = [target];
        let targets = (d.kind != DeliveryKind::LegacyJson).then_some(target_one.as_slice());
        self.recipients(
            sender,
            d.content_size,
            targets,
            d.kind == DeliveryKind::Ccb1,
        )
        .contains(&target)
    }
    fn update_current(&self, r: &Recipient) -> bool {
        let k = plain(r.key);
        self.live(k)
            && self.ready().contains(&k)
            && self.peers[&k.0].updates
            && self.peers[&k.0].login == r.login.0
            && self.peers[&k.0].binary == r.binary
    }
}

struct Harness {
    core: Core,
    model: Oracle,
    effects: Vec<Delivery>,
    snapshots: Vec<Vec<Key>>,
    updates: Vec<Recipient>,
}

impl Harness {
    fn new() -> Self {
        let mut result = Self {
            core: Core::new(),
            model: Oracle::default(),
            effects: vec![],
            snapshots: vec![],
            updates: vec![],
        };
        for user in [10, 10, 20] {
            let id = result.model.logins.len();
            let login = result
                .core
                .register_login(UserId(user), AuthEventId(id as u64 + 1))
                .id
                .unwrap();
            assert_eq!(login.0, id);
            result.model.logins.insert(id, (user, true));
        }
        result
    }
    fn connect(
        &mut self,
        id: usize,
        login: usize,
        generation: u64,
        options: (bool, bool, bool, Option<u64>),
    ) {
        let (binary, updates, no_echo, limit) = options;
        let k = (id, generation);
        let before = self.model.peers.get(&id).cloned();
        let expected = if !self.model.logins.contains_key(&login) {
            Status::Missing
        } else if !self.model.logins[&login].1 {
            Status::Revoked
        } else if id > self.model.peers.len() {
            Status::Missing
        } else if let Some(p) = &before {
            if p.login != login {
                Status::Conflict
            } else if p.generation > generation {
                Status::Stale
            } else if p.generation == generation {
                Status::Duplicate
            } else {
                Status::Applied
            }
        } else {
            Status::Applied
        };
        let actual = self.core.connect_with_capabilities(
            LoginId(login),
            key(k),
            no_echo,
            limit,
            Capabilities {
                binary,
                recipient_updates: updates,
            },
        );
        assert_eq!(actual.status, expected);
        if expected == Status::Applied {
            self.model.peers.insert(
                id,
                Peer {
                    login,
                    generation,
                    open: true,
                    binary,
                    updates,
                    no_echo,
                    limit,
                },
            );
        }
        let closes: Vec<_> = actual
            .effects
            .iter()
            .map(|e| match e {
                Effect::Close(k) => plain(*k),
                _ => panic!("connect delivered clipboard"),
            })
            .collect();
        let expected_closes: Vec<_> = before
            .filter(|p| expected == Status::Applied && p.open)
            .map(|p| vec![(id, p.generation)])
            .unwrap_or_default();
        assert_eq!(closes, expected_closes);
    }
    fn subscribe(&mut self, k: Key, id: u64, active: bool) {
        let current = self.model.live(k);
        let known = self.model.subscriptions.get(&(k, id)).copied();
        let actual = if active {
            self.core.subscribe(key(k), SubscriptionId(id))
        } else {
            self.core.unsubscribe(key(k), SubscriptionId(id))
        };
        assert!(actual.effects.is_empty());
        if current {
            if active && known.is_none() {
                self.model.subscriptions.insert((k, id), true);
            }
            if !active && known == Some(true) {
                self.model.subscriptions.insert((k, id), false);
            }
        }
    }
    fn disconnect(&mut self, k: Key) {
        let live = self.model.live(k);
        self.core.disconnect(key(k));
        if live {
            self.model.peers.get_mut(&k.0).unwrap().open = false;
        }
    }
    fn revoke(&mut self, login: usize, user: bool) {
        if user {
            self.core.revoke_user(UserId(login as u64));
            for (owner, valid) in self.model.logins.values_mut() {
                if *owner == login as u64 {
                    *valid = false;
                }
            }
        } else {
            self.core.revoke_login(LoginId(login));
            if let Some((_, valid)) = self.model.logins.get_mut(&login) {
                *valid = false;
            }
        }
        for peer in self.model.peers.values_mut() {
            if !self.model.logins[&peer.login].1 {
                peer.open = false;
            }
        }
    }
    fn discover(&mut self) {
        for user in [10, 20, 30] {
            let snapshot = self.core.discover(UserId(user));
            let keys: Vec<_> = snapshot.iter().map(|r| plain(r.key)).collect();
            assert_eq!(
                keys.iter().copied().collect::<BTreeSet<_>>(),
                self.model.visible(user, false)
            );
            assert_eq!(
                keys.len(),
                keys.iter().copied().collect::<BTreeSet<_>>().len()
            );
            for r in snapshot {
                let p = &self.model.peers[&r.key.id.0];
                assert_eq!((r.login.0, r.binary), (p.login, p.binary));
            }
            self.snapshots.push(keys);
            let updates = self.core.recipient_updates(UserId(user));
            assert_eq!(
                updates
                    .iter()
                    .map(|r| plain(r.key))
                    .collect::<BTreeSet<_>>(),
                self.model.visible(user, true)
            );
            self.updates.extend(updates);
        }
    }
    fn publish(
        &mut self,
        sender: Key,
        size: Option<u64>,
        targets: Option<&[Key]>,
        kind: DeliveryKind,
    ) {
        let message = MessageId(self.effects.len() as u64);
        let effects = if let Some(targets) = targets {
            let targets: Vec<_> = targets.iter().copied().map(key).collect();
            self.core
                .publish_targeted(key(sender), message, size, &targets, kind)
        } else {
            self.core.publish(key(sender), message, size)
        };
        let mut actual = BTreeSet::new();
        for e in effects {
            let Effect::Deliver(d) = e else {
                panic!("publish emitted close")
            };
            assert!(actual.insert(plain(d.target)), "duplicate target");
            assert_eq!(
                (d.sender, d.message, d.content_size, d.kind),
                (key(sender), message, size, kind)
            );
            self.effects.push(d);
        }
        assert_eq!(
            actual,
            self.model
                .recipients(sender, size, targets, kind == DeliveryKind::Ccb1)
        );
    }
    fn check(&self) {
        for d in &self.effects {
            assert_eq!(
                self.core.delivery_is_current(d),
                self.model.effect_current(d),
                "{d:?}"
            );
        }
        for r in &self.updates {
            assert_eq!(
                self.core.recipient_update_is_current(r),
                self.model.update_current(r),
                "{r:?}"
            );
        }
        for (&id, expected) in &self.model.peers {
            let actual = self.core.connections()[id];
            assert_eq!(
                (
                    actual.login.0,
                    actual.generation.0,
                    actual.open,
                    actual.no_self_echo,
                    actual.receive_limit,
                    actual.capabilities.binary,
                    actual.capabilities.recipient_updates
                ),
                (
                    expected.login,
                    expected.generation,
                    expected.open,
                    expected.no_echo,
                    expected.limit,
                    expected.binary,
                    expected.updates
                )
            );
        }
    }
}

#[test]
fn combinations_targeted_echo_and_binary_have_distinct_contracts() {
    for sender_binary in [false, true] {
        for sender_updates in [false, true] {
            for no_echo in [false, true] {
                let mut h = Harness::new();
                h.connect(0, 0, 0, (sender_binary, sender_updates, no_echo, Some(0)));
                for (id, binary, updates, login) in [
                    (1, true, true, 1),
                    (2, false, true, 1),
                    (3, true, false, 1),
                    (4, true, true, 2),
                ] {
                    h.connect(id, login, 0, (binary, updates, false, Some(4)));
                }
                h.discover(); // Capability declarations do not create readiness.
                for id in 0..5 {
                    h.subscribe((id, 0), 0, true);
                }
                h.discover();
                let targets = [
                    (0, 0),
                    (1, 0),
                    (1, 0),
                    (2, 0),
                    (3, 0),
                    (4, 0),
                    (100, 0),
                    (1, 1),
                ];
                for size in [None, Some(0), Some(4), Some(5), Some(u64::MAX)] {
                    h.publish((0, 0), size, None, DeliveryKind::LegacyJson);
                    h.publish((0, 0), size, Some(&targets), DeliveryKind::TargetedJson);
                    h.publish((0, 0), size, Some(&targets), DeliveryKind::Ccb1);
                    h.publish((0, 0), size, Some(&[]), DeliveryKind::Ccb1);
                }
                h.check();
            }
        }
    }
}

#[test]
fn stale_snapshots_and_control_tokens_do_not_authorize_reconnect_or_revocation() {
    let mut h = Harness::new();
    for id in 0..3 {
        h.connect(id, id.min(1), 0, (true, true, false, None));
        h.subscribe((id, 0), 0, true);
    }
    h.discover();
    let old = h.snapshots[0].clone();
    h.publish((0, 0), Some(5), Some(&old), DeliveryKind::Ccb1);
    h.connect(1, 1, 1, (false, true, false, None));
    h.subscribe((1, 1), 0, true);
    h.publish((0, 0), Some(5), Some(&old), DeliveryKind::Ccb1);
    h.subscribe((2, 0), 0, false);
    h.discover();
    h.check();
    h.subscribe((2, 0), 1, true);
    h.revoke(0, false);
    h.discover();
    h.check();
    h.revoke(10, true);
    h.check();
}

fn size() -> impl Strategy<Value = Option<u64>> {
    prop_oneof![Just(None), (0u64..8).prop_map(Some), Just(Some(u64::MAX))]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]
    #[test]
    fn lifecycle_capabilities_snapshots_and_effects_match_independent_sets(
        commands in prop::collection::vec((0u8..10, 0usize..8, 0u64..7, 0usize..5, any::<bool>(), any::<bool>(), any::<bool>(), size()), 1..100)
    ) {
        let mut h = Harness::new();
        for id in 0..4 { h.connect(id, id % 3, 0, (id != 2, id != 1, id == 3, Some(id as u64))); h.subscribe((id, 0), 0, true); }
        h.discover();
        for (action, slot, raw_generation, login, binary, updates, no_echo, size) in commands {
            let current = h.model.peers.get(&slot).map_or(0, |p| p.generation);
            let generation = match raw_generation % 4 { 0 => current, 1 => current.saturating_add(1), 2 => current.saturating_sub(1), _ => raw_generation };
            let k = (slot, generation);
            match action {
                0 => h.connect(slot, login, generation, (binary, updates, no_echo, size)),
                1 => h.subscribe(k, raw_generation, true),
                2 => h.subscribe(k, raw_generation, false),
                3 => h.disconnect(k),
                4 => h.revoke(login, false),
                5 => h.revoke(if binary { 10 } else { 20 }, true),
                6 => {
                    let id = h.model.logins.len();
                    let user = if binary { 10 } else { 20 };
                    let r = h.core.register_login(UserId(user), AuthEventId(id as u64 + 1));
                    prop_assert_eq!(r.id, Some(LoginId(id)));
                    h.model.logins.insert(id, (user, true));
                    // A fresh login gets a new identity; old slots retain ownership.
                    h.connect(h.model.peers.len(), id, 0, (binary, updates, no_echo, size));
                }
                _ => h.discover(),
            }
            let mut targets = h.snapshots[(slot + raw_generation as usize) % h.snapshots.len()].clone();
            targets.extend([k, k, (usize::MAX, u64::MAX)]);
            for sender in [k, (0, h.model.peers[&0].generation)] {
                h.publish(sender, size, None, DeliveryKind::LegacyJson);
                h.publish(sender, size, Some(&targets), DeliveryKind::TargetedJson);
                h.publish(sender, size, Some(&targets), DeliveryKind::Ccb1);
            }
            h.discover();
            h.check();
        }
    }
}

#[test]
fn invalid_internal_binary_size_kind_and_forged_tokens_are_rejected() {
    let mut h = Harness::new();
    for id in 0..2 {
        h.connect(id, id, 0, (true, true, false, None));
        h.subscribe((id, 0), 1, true);
    }
    let target = [key((1, 0))];
    assert!(
        h.core
            .publish_targeted(key((0, 0)), MessageId(1), None, &target, DeliveryKind::Ccb1)
            .is_empty()
    );
    assert!(
        h.core
            .publish_targeted(
                key((0, 0)),
                MessageId(1),
                Some(0),
                &target,
                DeliveryKind::LegacyJson
            )
            .is_empty()
    );
    let mut token = h.core.recipient_updates(UserId(10))[0];
    token.login = LoginId(usize::MAX);
    assert!(!h.core.recipient_update_is_current(&token));
    token = h.core.recipient_updates(UserId(10))[0];
    token.binary = false;
    assert!(!h.core.recipient_update_is_current(&token));
    let Effect::Deliver(mut d) = h.core.publish_targeted(
        key((0, 0)),
        MessageId(1),
        Some(0),
        &target,
        DeliveryKind::Ccb1,
    )[0] else {
        panic!("delivery expected")
    };
    d.content_size = None;
    assert!(!h.core.delivery_is_current(&d));
}
