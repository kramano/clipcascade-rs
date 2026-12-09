//! Serialized P2S state. Network/authentication/payload storage live outside this module.
use crate::recipients::{self, ConnectionSnapshot, LegacyPublish};
use crate::routing::{self, Policy, Snapshot};
pub use crate::routing::{Capabilities, DeliveryKind, Recipient};
use std::collections::HashMap;
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::std_specs::hash::hash_map_inv;

verus! {

broadcast use {vstd::std_specs::hash::group_hash_axioms, vstd::seq_lib::group_seq_properties};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct UserId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct AuthEventId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct LoginId(pub usize);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct ConnectionId(pub usize);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Generation(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct SubscriptionId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct MessageId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct ConnectionKey {
    pub id: ConnectionId,
    pub generation: Generation,
}
impl ConnectionKey {
    pub fn successor(&self) -> (next: Option<Self>)
        ensures match next {
            Some(k) => k.id == self.id && k.generation.0 == self.generation.0 + 1,
            None => self.generation.0 == u64::MAX,
        },
    {
        if self.generation.0 == u64::MAX { None }
        else { Some(Self { id: self.id, generation: Generation(self.generation.0 + 1) }) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Login {
    pub user: UserId,
    pub event: AuthEventId,
    pub valid: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Connection {
    pub login: LoginId,
    pub user: UserId,
    pub generation: Generation,
    pub open: bool,
    pub no_self_echo: bool,
    pub receive_limit: Option<u64>,
    pub capabilities: Capabilities,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Subscription {
    pub connection: ConnectionKey,
    pub id: SubscriptionId,
    pub active: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub enum Status { Applied, Duplicate, Missing, Stale, Revoked, Conflict, Exhausted, Closed }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Registration {
    pub status: Status,
    pub id: Option<LoginId>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Delivery {
    pub sender: ConnectionKey,
    pub sender_login: LoginId,
    pub target: ConnectionKey,
    pub target_login: LoginId,
    /// Immutable clipboard envelope in the adapter's payload store; never a routing identity.
    pub message: MessageId,
    pub content_size: Option<u64>,
    pub kind: DeliveryKind,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub enum Effect { Deliver(Delivery), Close(ConnectionKey) }
#[derive(Debug, PartialEq, Eq)]
pub struct Transition {
    pub status: Status,
    pub effects: Vec<Effect>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Core {
    logins: Vec<Login>,
    connections: Vec<Connection>,
    subscriptions: Vec<Subscription>,
    by_user: HashMap<u64, Vec<usize>>,
    subscribed: Vec<bool>,
}

impl Default for Core {
    fn default() -> (state: Self)
        ensures state.well_formed(), state.logins_spec().len() == 0,
            state.connections_spec().len() == 0, state.subscriptions_spec().len() == 0,
    {
        Self::new()
    }
}

spec fn indexed(index: Map<u64, Vec<usize>>, user: u64, id: usize) -> bool {
    index.contains_key(user) && index[user]@.contains(id)
}

impl Core {
    pub closed spec fn logins_spec(&self) -> Seq<Login> { self.logins@ }
    pub closed spec fn connections_spec(&self) -> Seq<Connection> { self.connections@ }
    pub closed spec fn subscriptions_spec(&self) -> Seq<Subscription> { self.subscriptions@ }

    pub closed spec fn well_formed(&self) -> bool {
        &&& hash_map_inv(&self.by_user)
        &&& self.subscribed.len() == self.connections.len()
        &&& (forall|i: int| 0 <= i < self.connections.len() ==>
            self.subscribed@[i] == self.ready(ConnectionKey { id: ConnectionId(i as usize), generation: self.connections@[i].generation }))
        &&& (forall|u: u64| self.by_user@.contains_key(u) ==>
            self.by_user@[u]@.len() > 0 && self.by_user@[u]@.no_duplicates())
        &&& (forall|u: u64, id: usize| #![trigger indexed(self.by_user@, u, id)] indexed(self.by_user@, u, id) ==
            (id < self.connections.len() && self.connections@[id as int].open && self.connections@[id as int].user.0 == u))
        &&& (forall|i: int, j: int| #![trigger self.logins@[i], self.logins@[j]]
            0 <= i < j < self.logins.len() ==> self.logins@[i].event != self.logins@[j].event)
        &&& (forall|i: int| #![trigger self.connections@[i]] 0 <= i < self.connections.len() ==> {
            let c = self.connections@[i];
            &&& c.login.0 < self.logins.len()
            &&& c.user == self.logins@[c.login.0 as int].user
            &&& (c.open ==> self.logins@[c.login.0 as int].valid)
        })
        &&& (forall|i: int| #![trigger self.subscriptions@[i]] 0 <= i < self.subscriptions.len() ==> {
            let s = self.subscriptions@[i];
            &&& s.connection.id.0 < self.connections.len()
            &&& s.connection.generation.0 <= self.connections@[s.connection.id.0 as int].generation.0
        })
        &&& (forall|i: int, j: int| #![trigger self.subscriptions@[i], self.subscriptions@[j]]
            0 <= i < j < self.subscriptions.len() ==>
            self.subscriptions@[i].connection != self.subscriptions@[j].connection
            || self.subscriptions@[i].id != self.subscriptions@[j].id)
    }

    pub closed spec fn live(&self, key: ConnectionKey) -> bool {
        key.id.0 < self.connections.len()
        && self.connections@[key.id.0 as int].generation == key.generation
        && self.connections@[key.id.0 as int].open
        && self.logins@[self.connections@[key.id.0 as int].login.0 as int].valid
    }
    pub closed spec fn ready(&self, key: ConnectionKey) -> bool {
        exists|i: int| 0 <= i < self.subscriptions.len()
            && self.subscriptions@[i].connection == key && self.subscriptions@[i].active
    }
    pub closed spec fn snapshot_at(&self, i: int) -> ConnectionSnapshot {
        let c = self.connections@[i];
        ConnectionSnapshot {
            id: i as u64, user_id: c.user.0,
            login_valid: c.open && self.logins@[c.login.0 as int].valid,
            subscribed: self.ready(ConnectionKey { id: ConnectionId(i as usize), generation: c.generation }),
            receive_limit: c.receive_limit,
        }
    }
    pub closed spec fn publish_policy(&self, sender: ConnectionKey, size: Option<u64>) -> LegacyPublish {
        let c = self.connections@[sender.id.0 as int];
        LegacyPublish { user_id: c.user.0, sender_id: sender.id.0 as u64,
            sender_login_valid: self.live(sender), no_self_echo: c.no_self_echo,
            content_size: size }
    }
    pub closed spec fn deliverable(&self, d: Delivery) -> bool {
        &&& self.live(d.sender)
        &&& self.live(d.target)
        &&& self.connections@[d.sender.id.0 as int].login == d.sender_login
        &&& self.connections@[d.target.id.0 as int].login == d.target_login
        &&& match d.kind {
            DeliveryKind::LegacyJson => recipients::eligible(self.publish_policy(d.sender, d.content_size), self.snapshot_at(d.target.id.0 as int)),
            _ => routing::eligible(self.extended_policy(d.sender, d.content_size, d.kind), self.extended_snapshot_at(d.target.id.0 as int)),
        }
    }

    pub closed spec fn extended_snapshot_at(&self, i: int) -> Snapshot {
        let c = self.connections@[i];
        let key = ConnectionKey { id: ConnectionId(i as usize), generation: c.generation };
        Snapshot { recipient: Recipient { key, login: c.login, binary: c.capabilities.binary },
            user: c.user, live: self.live(key), ready: self.ready(key),
            updates: c.capabilities.recipient_updates, receive_limit: c.receive_limit }
    }
    pub closed spec fn extended_policy(&self, sender: ConnectionKey, size: Option<u64>, kind: DeliveryKind) -> Policy {
        let c = self.connections@[sender.id.0 as int];
        Policy { sender, user: c.user, sender_live: self.live(sender),
            sender_binary: c.capabilities.binary, no_self_echo: c.no_self_echo,
            content_size: size, kind }
    }
    pub closed spec fn update_current(&self, r: Recipient) -> bool {
        self.live(r.key) && self.ready(r.key)
        && self.connections@[r.key.id.0 as int].login == r.login
        && self.connections@[r.key.id.0 as int].capabilities.recipient_updates
        && self.connections@[r.key.id.0 as int].capabilities.binary == r.binary
    }

    /// Update a single user's compact live-ID bucket; empty buckets disappear.
    fn index_connection(&mut self, user: u64, id: usize, open: bool)
        requires hash_map_inv(&old(self).by_user),
            forall|u: u64| old(self).by_user@.contains_key(u) ==> old(self).by_user@[u]@.no_duplicates(),
        ensures hash_map_inv(&final(self).by_user),
            final(self).logins == old(self).logins,
            final(self).connections == old(self).connections,
            final(self).subscriptions == old(self).subscriptions,
            final(self).subscribed == old(self).subscribed,
            forall|u: u64| u != user ==> final(self).by_user@.contains_key(u) == old(self).by_user@.contains_key(u)
                && (old(self).by_user@.contains_key(u) ==> final(self).by_user@[u] == old(self).by_user@[u]),
            final(self).by_user@.contains_key(user) ==> final(self).by_user@[user]@.len() > 0
                && final(self).by_user@[user]@.no_duplicates(),
            forall|u: u64, k: usize| #[trigger] indexed(final(self).by_user@, u, k) ==
                (if u == user && k == id { open } else { indexed(old(self).by_user@, u, k) }),
    {
        let ghost initial = self.by_user@;
        let previous = self.by_user.remove(&user).unwrap_or_default();
        let mut ids: Vec<usize> = Vec::new();
        let mut i = 0;
        while i < previous.len()
            invariant i <= previous.len(), ids@.no_duplicates(),
                self.by_user@ == initial.remove(user), hash_map_inv(&self.by_user), initial == old(self).by_user@,
                previous@ == (if initial.contains_key(user) { initial[user]@ } else { Seq::empty() }),
                previous@.no_duplicates(),
                forall|k: usize| #[trigger] ids@.contains(k) == (k != id && exists|j: int| 0 <= j < i && previous@[j] == k),
            decreases previous.len() - i,
        {
            let ghost before = ids@;
            if previous[i] != id {
                proof {
                    assert(!ids@.contains(previous@[i as int])) by {
                        if ids@.contains(previous@[i as int]) {
                            let j = choose|j: int| 0 <= j < i && previous@[j] == previous@[i as int];
                            assert(previous@[j] != previous@[i as int]);
                        }
                    }
                }
                ids.push(previous[i]);
            }
            proof {
                assert forall|k: usize| #[trigger] ids@.contains(k) == (k != id && exists|j: int| 0 <= j < i + 1 && previous@[j] == k) by {
                    if k != id && exists|j: int| 0 <= j < i + 1 && previous@[j] == k {
                        let j = choose|j: int| 0 <= j < i + 1 && previous@[j] == k;
                        if j < i { assert(before.contains(k)); }
                    }
                }
            }
            i += 1;
        }
        proof {
            assert forall|k: usize| #[trigger] ids@.contains(k) == (k != id && previous@.contains(k)) by {
                if previous@.contains(k) {
                    let j = choose|j: int| 0 <= j < previous.len() && previous@[j] == k;
                }
            }
        }
        proof { assert(!ids@.contains(id)); }
        if open { ids.push(id); }
        proof { assert(ids@.no_duplicates()); }
        proof {
            assert forall|k: usize| #[trigger] ids@.contains(k) == (if k == id { open } else { indexed(initial, user, k) }) by {}
        }
        let ghost contents = ids@;
        if !ids.is_empty() { self.by_user.insert(user, ids); }
        proof {
            assert forall|u: u64, k: usize| #[trigger] indexed(self.by_user@, u, k) ==
                (if u == user && k == id { open } else { indexed(old(self).by_user@, u, k) }) by {
                    if u == user {
                        assert(indexed(self.by_user@, u, k) == contents.contains(k));
                    }
                }
        }
    }

    fn user_connections(&self, user: u64) -> (ids: &[usize])
        requires self.well_formed(),
        ensures ids@.no_duplicates(),
            forall|j: int| 0 <= j < ids.len() ==> ids@[j] < self.connections.len()
                && self.connections@[ids@[j] as int].open && self.connections@[ids@[j] as int].user.0 == user,
            forall|i: int| 0 <= i < self.connections.len() && self.connections@[i].open && self.connections@[i].user.0 == user
                ==> ids@.contains(i as usize),
    {
        let ids: &[usize] = match self.by_user.get(&user) { Some(ids) => ids.as_slice(), None => &[] };
        proof {
            assert forall|j: int| 0 <= j < ids.len() implies ids@[j] < self.connections.len()
                && self.connections@[ids@[j] as int].open && self.connections@[ids@[j] as int].user.0 == user by {
                assert(indexed(self.by_user@, user, ids@[j]));
            }
            assert forall|i: int| 0 <= i < self.connections.len() && self.connections@[i].open && self.connections@[i].user.0 == user
                implies ids@.contains(i as usize) by {
                assert(indexed(self.by_user@, user, i as usize));
            }
        }
        ids
    }

    pub fn new() -> (state: Self)
        ensures state.well_formed(), state.logins_spec().len() == 0,
            state.connections_spec().len() == 0, state.subscriptions_spec().len() == 0,
    {
        Self { logins: Vec::new(), connections: Vec::new(), subscriptions: Vec::new(), by_user: HashMap::new(), subscribed: Vec::new() }
    }
    pub fn logins(&self) -> (result: &[Login]) ensures result@ == self.logins_spec() { self.logins.as_slice() }
    pub fn connections(&self) -> (result: &[Connection]) ensures result@ == self.connections_spec() { self.connections.as_slice() }
    pub fn subscriptions(&self) -> (result: &[Subscription]) ensures result@ == self.subscriptions_spec() { self.subscriptions.as_slice() }
    pub fn next_connection_id(&self) -> (id: ConnectionId) ensures id.0 == self.connections_spec().len() {
        ConnectionId(self.connections.len())
    }

    /// Auth layer serializes successful authentication/registration against revoke_user.
    /// A replay must retain its globally stable event token, including after revocation.
    pub fn register_login(&mut self, user: UserId, event: AuthEventId) -> (result: Registration)
        requires old(self).well_formed(),
        ensures final(self).well_formed(),
            final(self).connections_spec() == old(self).connections_spec(),
            final(self).subscriptions_spec() == old(self).subscriptions_spec(),
            final(self).logins_spec().len() >= old(self).logins_spec().len(),
            forall|i: int| 0 <= i < old(self).logins_spec().len() ==> final(self).logins_spec()[i] == old(self).logins_spec()[i],
            result.status != Status::Applied ==> *final(self) == *old(self),
            result.status == Status::Applied ==> result.id == Some(LoginId(old(self).logins_spec().len() as usize))
                && final(self).logins_spec() == old(self).logins_spec().push(Login { user, event, valid: true }),
            match result.id {
                Some(id) => id.0 < final(self).logins_spec().len()
                    && final(self).logins_spec()[id.0 as int].user == user
                    && final(self).logins_spec()[id.0 as int].event == event,
                None => result.status == Status::Conflict || result.status == Status::Exhausted,
            },
    {
        let mut i = 0;
        while i < self.logins.len()
            invariant i <= self.logins.len(), *self == *old(self), self.well_formed(),
                forall|j: int| 0 <= j < i ==> self.logins@[j].event != event,
            decreases self.logins.len() - i,
        {
            if self.logins[i].event.0 == event.0 {
                return if self.logins[i].user.0 == user.0 {
                    Registration { status: Status::Duplicate, id: Some(LoginId(i)) }
                } else { Registration { status: Status::Conflict, id: None } };
            }
            i += 1;
        }
        if self.logins.len() == usize::MAX {
            return Registration { status: Status::Exhausted, id: None };
        }
        let id = LoginId(self.logins.len());
        self.logins.push(Login { user, event, valid: true });
        Registration { status: Status::Applied, id: Some(id) }
    }

    fn key_status(&self, key: ConnectionKey) -> (status: Status)
        requires self.well_formed(),
        ensures (status == Status::Applied) == self.live(key),
            status == Status::Closed ==> key.id.0 < self.connections.len()
                && self.connections@[key.id.0 as int].generation == key.generation
                && !self.connections@[key.id.0 as int].open,
    {
        if key.id.0 >= self.connections.len() { return Status::Missing; }
        let c = self.connections[key.id.0];
        if c.generation.0 != key.generation.0 { return Status::Stale; }
        if !self.logins[c.login.0].valid { return Status::Revoked; }
        if !c.open { return Status::Closed; }
        Status::Applied
    }

    pub fn connect(&mut self, login: LoginId, key: ConnectionKey, no_self_echo: bool, receive_limit: Option<u64>) -> (result: Transition)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).logins_spec() == old(self).logins_spec(),
            final(self).subscriptions_spec() == old(self).subscriptions_spec(),
            result.status != Status::Applied ==> *final(self) == *old(self),
            result.status == Status::Applied ==> final(self).live(key)
                && final(self).connections_spec()[key.id.0 as int].login == login,
            forall|i: int| 0 <= i < old(self).connections_spec().len() && i != key.id.0
                ==> final(self).connections_spec()[i] == old(self).connections_spec()[i],
            forall|i: int| 0 <= i < old(self).connections_spec().len()
                ==> final(self).connections_spec()[i].login == old(self).connections_spec()[i].login
                    && final(self).connections_spec()[i].generation.0 >= old(self).connections_spec()[i].generation.0,
            key.id.0 < old(self).connections_spec().len()
                && key.generation.0 <= old(self).connections_spec()[key.id.0 as int].generation.0
                ==> *final(self) == *old(self),
    {
        self.connect_with_capabilities(login, key, no_self_echo, receive_limit,
            Capabilities { binary: false, recipient_updates: false })
    }

    pub fn connect_with_capabilities(&mut self, login: LoginId, key: ConnectionKey, no_self_echo: bool, receive_limit: Option<u64>, capabilities: Capabilities) -> (result: Transition)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).logins_spec() == old(self).logins_spec(),
            final(self).subscriptions_spec() == old(self).subscriptions_spec(),
            result.status != Status::Applied ==> *final(self) == *old(self),
            result.status == Status::Applied ==> final(self).live(key)
                && final(self).connections_spec()[key.id.0 as int].login == login
                && final(self).connections_spec()[key.id.0 as int].capabilities == capabilities
                && final(self).connections_spec()[key.id.0 as int].receive_limit == receive_limit
                && final(self).connections_spec()[key.id.0 as int].no_self_echo == no_self_echo,
            forall|i: int| 0 <= i < old(self).connections_spec().len() && i != key.id.0
                ==> final(self).connections_spec()[i] == old(self).connections_spec()[i],
            forall|i: int| 0 <= i < old(self).connections_spec().len()
                ==> final(self).connections_spec()[i].login == old(self).connections_spec()[i].login
                    && final(self).connections_spec()[i].generation.0 >= old(self).connections_spec()[i].generation.0,
            key.id.0 < old(self).connections_spec().len()
                && key.generation.0 <= old(self).connections_spec()[key.id.0 as int].generation.0
                ==> *final(self) == *old(self),
    {
        let mut effects = Vec::new();
        if login.0 >= self.logins.len() { return Transition { status: Status::Missing, effects }; }
        if !self.logins[login.0].valid { return Transition { status: Status::Revoked, effects }; }
        if key.id.0 > self.connections.len() { return Transition { status: Status::Missing, effects }; }
        if key.id.0 == self.connections.len() {
            if self.connections.len() == usize::MAX { return Transition { status: Status::Exhausted, effects }; }
            self.subscribed.push(false);
            self.connections.push(Connection { login, user: self.logins[login.0].user,
                generation: key.generation, open: true, no_self_echo, receive_limit, capabilities });
        } else {
            let c = self.connections[key.id.0];
            if c.login.0 != login.0 { return Transition { status: Status::Conflict, effects }; }
            if key.generation.0 < c.generation.0 { return Transition { status: Status::Stale, effects }; }
            if key.generation.0 == c.generation.0 { return Transition { status: Status::Duplicate, effects }; }
            if c.open { effects.push(Effect::Close(ConnectionKey { id: key.id, generation: c.generation })); }
            self.subscribed.set(key.id.0, false);
            self.connections.set(key.id.0, Connection { login, user: c.user, generation: key.generation,
                open: true, no_self_echo, receive_limit, capabilities });
        }
        self.index_connection(self.logins[login.0].user.0, key.id.0, true);
        proof { assert(self.live(key)); } // CONNECT_LIVE
        Transition { status: Status::Applied, effects }
    }

    fn subscription_index(&self, key: ConnectionKey, id: SubscriptionId) -> (result: Option<usize>)
        ensures match result {
            Some(i) => i < self.subscriptions.len() && self.subscriptions@[i as int].connection == key
                && self.subscriptions@[i as int].id == id,
            None => forall|i: int| 0 <= i < self.subscriptions.len()
                ==> self.subscriptions@[i].connection != key || self.subscriptions@[i].id != id,
        },
    {
        let mut i = 0;
        while i < self.subscriptions.len()
            invariant i <= self.subscriptions.len(),
                forall|j: int| 0 <= j < i ==> self.subscriptions@[j].connection != key || self.subscriptions@[j].id != id,
            decreases self.subscriptions.len() - i,
        {
            let s = self.subscriptions[i];
            if s.connection.id.0 == key.id.0 && s.connection.generation.0 == key.generation.0 && s.id.0 == id.0 { return Some(i); }
            i += 1;
        }
        None
    }

    pub fn subscribe(&mut self, key: ConnectionKey, id: SubscriptionId) -> (result: Transition)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).logins_spec() == old(self).logins_spec(),
            final(self).connections_spec() == old(self).connections_spec(),
            result.status != Status::Applied ==> *final(self) == *old(self),
            !old(self).live(key) ==> *final(self) == *old(self),
            result.status == Status::Applied ==> final(self).ready(key),
    {
        let effects = Vec::new();
        let status = self.key_status(key);
        if status != Status::Applied { return Transition { status, effects }; }
        if self.subscription_index(key, id).is_some() { return Transition { status: Status::Duplicate, effects }; }
        if self.subscriptions.len() == usize::MAX { return Transition { status: Status::Exhausted, effects }; }
        let ghost new_index = self.subscriptions.len();
        self.subscriptions.push(Subscription { connection: key, id, active: true });
        self.subscribed.set(key.id.0, true);
        proof { assert(self.subscriptions@[new_index as int].connection == key); }
        proof {
            assert forall|j: int| 0 <= j < self.connections.len() implies
                self.subscribed@[j] == self.ready(ConnectionKey { id: ConnectionId(j as usize), generation: self.connections@[j].generation }) by {
                let k = ConnectionKey { id: ConnectionId(j as usize), generation: self.connections@[j].generation };
                if j != key.id.0 {
                    if self.ready(k) {
                        let n = choose|n: int| 0 <= n < self.subscriptions.len() && self.subscriptions@[n].connection == k && self.subscriptions@[n].active;
                        assert(old(self).subscriptions@[n].connection == k && old(self).subscriptions@[n].active);
                        assert(old(self).ready(k));
                    }
                    if old(self).ready(k) {
                        let n = choose|n: int| 0 <= n < old(self).subscriptions.len() && old(self).subscriptions@[n].connection == k && old(self).subscriptions@[n].active;
                        assert(self.subscriptions@[n].connection == k && self.subscriptions@[n].active);
                        assert(self.ready(k));
                    }
                }
            }
        }

        Transition { status: Status::Applied, effects }
    }
    pub fn unsubscribe(&mut self, key: ConnectionKey, id: SubscriptionId) -> (result: Transition)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).logins_spec() == old(self).logins_spec(),
            final(self).connections_spec() == old(self).connections_spec(),
            result.status != Status::Applied ==> *final(self) == *old(self),
            !old(self).live(key) ==> *final(self) == *old(self),
            final(self).subscriptions_spec().len() == old(self).subscriptions_spec().len(),
            forall|i: int| #![trigger final(self).subscriptions_spec()[i]]
                0 <= i < final(self).subscriptions_spec().len() ==> {
                let before = old(self).subscriptions_spec()[i];
                let after = final(self).subscriptions_spec()[i];
                &&& after.connection == before.connection && after.id == before.id
                &&& (before.connection != key || before.id != id ==> after == before)
                &&& (old(self).live(key) && before.connection == key && before.id == id ==> !after.active)
            },
    {
        let effects = Vec::new();
        let status = self.key_status(key);
        if status != Status::Applied { return Transition { status, effects }; }
        match self.subscription_index(key, id) {
            None => Transition { status: Status::Missing, effects },
            Some(i) => {
                let s = self.subscriptions[i];
                if !s.active { return Transition { status: Status::Duplicate, effects }; }
                self.subscriptions.set(i, Subscription { active: false, ..s });
                let ready = self.scan_subscription(key);
                self.subscribed.set(key.id.0, ready);
        proof {
            assert forall|j: int| 0 <= j < self.connections.len() implies
                self.subscribed@[j] == self.ready(ConnectionKey { id: ConnectionId(j as usize), generation: self.connections@[j].generation }) by {
                let k = ConnectionKey { id: ConnectionId(j as usize), generation: self.connections@[j].generation };
                if j != key.id.0 {
                    if self.ready(k) {
                        let n = choose|n: int| 0 <= n < self.subscriptions.len() && self.subscriptions@[n].connection == k && self.subscriptions@[n].active;
                        assert(old(self).subscriptions@[n].connection == k && old(self).subscriptions@[n].active);
                        assert(old(self).ready(k));
                    }
                    if old(self).ready(k) {
                        let n = choose|n: int| 0 <= n < old(self).subscriptions.len() && old(self).subscriptions@[n].connection == k && old(self).subscriptions@[n].active;
                        assert(self.subscriptions@[n].connection == k && self.subscriptions@[n].active);
                        assert(self.ready(k));
                    }
                }
            }
        }

                Transition { status: Status::Applied, effects }
            },
        }
    }
    pub fn disconnect(&mut self, key: ConnectionKey) -> (result: Transition)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).logins_spec() == old(self).logins_spec(),
            final(self).subscriptions_spec() == old(self).subscriptions_spec(),
            result.status != Status::Applied ==> *final(self) == *old(self),
            !old(self).live(key) ==> *final(self) == *old(self),
            result.status == Status::Applied ==> !final(self).live(key),
            final(self).connections_spec().len() == old(self).connections_spec().len(),
            forall|i: int| 0 <= i < final(self).connections_spec().len() && i != key.id.0
                ==> final(self).connections_spec()[i] == old(self).connections_spec()[i],
    {
        let mut effects = Vec::new();
        let status = self.key_status(key);
        if status != Status::Applied {
            return Transition { status: if status == Status::Closed { Status::Duplicate } else { status }, effects };
        }
        let c = self.connections[key.id.0];
        self.connections.set(key.id.0, Connection { open: false, ..c });
        self.index_connection(c.user.0, key.id.0, false);
        effects.push(Effect::Close(key));
        proof { assert(!self.live(key)); } // DISCONNECT_CURRENT
        Transition { status: Status::Applied, effects }
    }

    pub fn revoke_login(&mut self, login: LoginId) -> (result: Transition)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).logins_spec().len() == old(self).logins_spec().len(),
            final(self).connections_spec().len() == old(self).connections_spec().len(),
            final(self).subscriptions_spec() == old(self).subscriptions_spec(),
            login.0 < final(self).logins_spec().len() ==> !final(self).logins_spec()[login.0 as int].valid,
            forall|i: int| #![trigger final(self).logins_spec()[i]] 0 <= i < final(self).logins_spec().len()
                ==> final(self).logins_spec()[i].user == old(self).logins_spec()[i].user
                    && final(self).logins_spec()[i].event == old(self).logins_spec()[i].event,
            forall|i: int| 0 <= i < final(self).logins_spec().len() && i != login.0 ==> final(self).logins_spec()[i] == old(self).logins_spec()[i],
            forall|i: int| 0 <= i < final(self).connections_spec().len() ==> {
                &&& final(self).connections_spec()[i].login == old(self).connections_spec()[i].login
                &&& final(self).connections_spec()[i].generation == old(self).connections_spec()[i].generation
                &&& final(self).connections_spec()[i].user == old(self).connections_spec()[i].user
                &&& (final(self).connections_spec()[i].login != login ==> final(self).connections_spec()[i] == old(self).connections_spec()[i])
            },
            result.status != Status::Applied ==> *final(self) == *old(self),
    {
        let mut effects = Vec::new();
        if login.0 >= self.logins.len() { return Transition { status: Status::Missing, effects }; }
        if !self.logins[login.0].valid { return Transition { status: Status::Duplicate, effects }; }
        let mut i = 0;
        while i < self.connections.len()
            invariant self.well_formed(), i <= self.connections.len(),
                self.logins@ == old(self).logins@, self.subscriptions@ == old(self).subscriptions@,
                self.connections.len() == old(self).connections.len(),
                forall|j: int| 0 <= j < self.connections.len() ==> {
                    &&& self.connections@[j].login == old(self).connections@[j].login
                    &&& self.connections@[j].generation == old(self).connections@[j].generation
                    &&& self.connections@[j].user == old(self).connections@[j].user
                    &&& (j >= i || self.connections@[j].login != login ==> self.connections@[j] == old(self).connections@[j])
                    &&& (j < i && self.connections@[j].login == login ==> !self.connections@[j].open)
                },
            decreases self.connections.len() - i,
        {
            let c = self.connections[i];
            if c.login.0 == login.0 && c.open {
                self.connections.set(i, Connection { open: false, ..c });
                self.index_connection(c.user.0, i, false);
                effects.push(Effect::Close(ConnectionKey { id: ConnectionId(i), generation: c.generation }));
            }
            i += 1;
        }
        let entry = self.logins[login.0];
        self.logins.set(login.0, Login { valid: false, ..entry });
        proof { assert(!self.logins@[login.0 as int].valid); } // REVOKE_LOGIN
        Transition { status: Status::Applied, effects }
    }

    pub fn revoke_user(&mut self, user: UserId) -> (result: Transition)
        requires old(self).well_formed(),
        ensures final(self).well_formed(),
            forall|i: int| 0 <= i < final(self).logins_spec().len() && final(self).logins_spec()[i].user == user ==> !final(self).logins_spec()[i].valid,
            final(self).logins_spec().len() == old(self).logins_spec().len(),
            final(self).connections_spec().len() == old(self).connections_spec().len(),
            final(self).subscriptions_spec() == old(self).subscriptions_spec(),
            forall|j: int| #![trigger final(self).logins_spec()[j]] 0 <= j < final(self).logins_spec().len() ==> {
                &&& final(self).logins_spec()[j].user == old(self).logins_spec()[j].user
                &&& final(self).logins_spec()[j].event == old(self).logins_spec()[j].event
                &&& (old(self).logins_spec()[j].user != user ==> final(self).logins_spec()[j] == old(self).logins_spec()[j])
            },
            forall|j: int| #![trigger final(self).connections_spec()[j]] 0 <= j < final(self).connections_spec().len() ==> {
                &&& final(self).connections_spec()[j].user == old(self).connections_spec()[j].user
                &&& final(self).connections_spec()[j].login == old(self).connections_spec()[j].login
                &&& final(self).connections_spec()[j].generation == old(self).connections_spec()[j].generation
                &&& (old(self).connections_spec()[j].user != user ==> final(self).connections_spec()[j] == old(self).connections_spec()[j])
            },
    {
        let mut effects = Vec::new();
        let mut changed = false;
        let mut i = 0;
        while i < self.logins.len()
            invariant self.well_formed(), i <= self.logins.len(),
                self.logins.len() == old(self).logins.len(), self.connections.len() == old(self).connections.len(),
                self.subscriptions@ == old(self).subscriptions@,
                forall|j: int| 0 <= j < i && self.logins@[j].user == user ==> !self.logins@[j].valid,
                forall|j: int| #![trigger self.logins@[j]] 0 <= j < self.logins.len() ==> {
                    &&& self.logins@[j].user == old(self).logins@[j].user
                    &&& self.logins@[j].event == old(self).logins@[j].event
                    &&& (old(self).logins@[j].user != user ==> self.logins@[j] == old(self).logins@[j])
                },
                forall|j: int| #![trigger self.connections@[j]] 0 <= j < self.connections.len() ==> {
                    &&& self.connections@[j].user == old(self).connections@[j].user
                    &&& self.connections@[j].login == old(self).connections@[j].login
                    &&& self.connections@[j].generation == old(self).connections@[j].generation
                    &&& (old(self).connections@[j].user != user ==> self.connections@[j] == old(self).connections@[j])
                },
            decreases self.logins.len() - i,
        {
            if self.logins[i].user.0 == user.0 && self.logins[i].valid {
                let transition = self.revoke_login(LoginId(i));
                let mut j = 0;
                while j < transition.effects.len()
                    invariant j <= transition.effects.len(),
                    decreases transition.effects.len() - j,
                {
                    effects.push(transition.effects[j]);
                    j += 1;
                }
                changed = true;
            }
            i += 1;
        }
        Transition { status: if changed { Status::Applied } else { Status::Duplicate }, effects }
    }

    fn scan_subscription(&self, key: ConnectionKey) -> (result: bool)
        ensures result == self.ready(key),
    {
        let mut i = 0;
        while i < self.subscriptions.len()
            invariant i <= self.subscriptions.len(),
                forall|j: int| 0 <= j < i ==> self.subscriptions@[j].connection != key || !self.subscriptions@[j].active,
            decreases self.subscriptions.len() - i,
        {
            let s = self.subscriptions[i];
            if s.connection.id.0 == key.id.0 && s.connection.generation.0 == key.generation.0 && s.active { return true; }
            i += 1;
        }
        false
    }

    fn has_subscription(&self, key: ConnectionKey) -> (result: bool)
        requires self.well_formed(), key.id.0 < self.connections.len(),
            self.connections@[key.id.0 as int].generation == key.generation,
        ensures result == self.ready(key),
    {
        self.subscribed[key.id.0]
    }

    fn snapshot(&self, user: u64) -> (result: Vec<ConnectionSnapshot>)
        requires self.well_formed(),
        ensures
            forall|j: int| #![trigger result@[j]] 0 <= j < result.len() ==>
                result@[j].id < self.connections.len() && result@[j] == self.snapshot_at(result@[j].id as int),
            forall|i: int| 0 <= i < self.connections.len() && self.connections@[i].open && self.connections@[i].user.0 == user
                ==> result@.contains(self.snapshot_at(i)),
            recipients::unique_ids(result@),
    {
        let ids = self.user_connections(user);
        let mut result = Vec::new();
        let mut i = 0;
        while i < ids.len()
            invariant self.well_formed(), i <= ids.len(), result.len() == i, ids@.no_duplicates(),
                forall|j: int| 0 <= j < ids.len() ==> ids@[j] < self.connections.len(),
                forall|j: int| #![trigger result@[j]] 0 <= j < i ==> result@[j] == self.snapshot_at(ids@[j] as int),
            decreases ids.len() - i,
        {
            let id = ids[i];
            let c = self.connections[id];
            result.push(ConnectionSnapshot { id: id as u64, user_id: c.user.0,
                login_valid: c.open && self.logins[c.login.0].valid,
                subscribed: self.has_subscription(ConnectionKey { id: ConnectionId(id), generation: c.generation }),
                receive_limit: c.receive_limit });
            proof { assert(result@[i as int] == self.snapshot_at(id as int)); } // SNAPSHOT_AUTHORITATIVE
            i += 1;
        }
        proof {
            assert forall|k: int| 0 <= k < self.connections.len() && self.connections@[k].open && self.connections@[k].user.0 == user
                implies result@.contains(self.snapshot_at(k)) by {
                let j = choose|j: int| 0 <= j < ids.len() && ids@[j] == k;
                assert(result@[j] == self.snapshot_at(k));
            }
        }
        result
    }

    fn extended_snapshot_one(&self, i: usize) -> (snapshot: Snapshot)
        requires self.well_formed(), i < self.connections.len(),
        ensures snapshot == self.extended_snapshot_at(i as int),
    {
        let c = self.connections[i];
        let key = ConnectionKey { id: ConnectionId(i), generation: c.generation };
        Snapshot { recipient: Recipient { key, login: c.login, binary: c.capabilities.binary },
            user: c.user, live: c.open && self.logins[c.login.0].valid,
            ready: self.has_subscription(key), updates: c.capabilities.recipient_updates,
            receive_limit: c.receive_limit }
    }

    fn extended_snapshot(&self, ids: &[usize]) -> (result: Vec<Snapshot>)
        requires self.well_formed(), ids@.no_duplicates(),
            forall|j: int| 0 <= j < ids.len() ==> ids@[j] < self.connections.len(),
        ensures result.len() == ids.len(),
            forall|j: int| #![trigger result@[j]] 0 <= j < result.len() ==>
                result@[j] == self.extended_snapshot_at(ids@[j] as int),
            routing::unique_keys(result@),
    {
        let mut result = Vec::new();
        let mut i = 0;
        while i < ids.len()
            invariant self.well_formed(), i <= ids.len(), result.len() == i,
                forall|j: int| 0 <= j < ids.len() ==> ids@[j] < self.connections.len(),
                forall|j: int| #![trigger result@[j]] 0 <= j < i ==> result@[j] == self.extended_snapshot_at(ids@[j] as int),
            decreases ids.len() - i,
        {
            result.push(self.extended_snapshot_one(ids[i]));
            i += 1;
        }
        result
    }

    /// Resolve exact requested generations directly, deduplicating only this request.
    fn targeted_ids(&self, targets: &[ConnectionKey]) -> (ids: Vec<usize>)
        requires self.well_formed(),
        ensures ids@.no_duplicates(),
            forall|j: int| 0 <= j < ids.len() ==> ids@[j] < self.connections.len(),
            forall|k: int| 0 <= k < self.connections.len()
                && targets@.contains(self.extended_snapshot_at(k).recipient.key) ==> ids@.contains(k as usize),
    {
        let mut ids: Vec<usize> = Vec::new();
        let mut i = 0;
        while i < targets.len()
            invariant self.well_formed(), i <= targets.len(), ids@.no_duplicates(),
                forall|j: int| 0 <= j < ids.len() ==> ids@[j] < self.connections.len(),
                forall|j: int| 0 <= j < i && targets@[j].id.0 < self.connections.len()
                    && self.connections@[targets@[j].id.0 as int].generation == targets@[j].generation
                    ==> ids@.contains(targets@[j].id.0),
            decreases targets.len() - i,
        {
            let key = targets[i];
            if key.id.0 < self.connections.len()
                && self.connections[key.id.0].generation.0 == key.generation.0
                && !ids.contains(&key.id.0) {
                ids.push(key.id.0);
            }
            i += 1;
        }
        proof {
            assert forall|k: int| 0 <= k < self.connections.len()
                && targets@.contains(self.extended_snapshot_at(k).recipient.key) implies ids@.contains(k as usize) by {
                let j = choose|j: int| 0 <= j < targets.len() && targets@[j] == self.extended_snapshot_at(k).recipient.key;
            }
        }
        ids
    }

    fn discovery(&self, user: UserId, updates_only: bool) -> (result: Vec<Recipient>)
        requires self.well_formed(),
        ensures result@.no_duplicates(),
            forall|r: int| #![trigger result@[r]] 0 <= r < result.len() ==>
                result@[r].key.id.0 < self.connections.len()
                && result@[r] == self.extended_snapshot_at(result@[r].key.id.0 as int).recipient
                && routing::visible(user, self.extended_snapshot_at(result@[r].key.id.0 as int), updates_only),
            forall|i: int| 0 <= i < self.connections.len()
                && routing::visible(user, self.extended_snapshot_at(i), updates_only)
                ==> result@.contains(self.extended_snapshot_at(i).recipient),
    {
        let ids = self.user_connections(user.0);
        let snapshot = self.extended_snapshot(ids);
        let result = routing::select_discovery(user, snapshot.as_slice(), updates_only);
        proof {
            assert(routing::discovery_sound_prefix(user, snapshot@, updates_only, result@, snapshot.len() as nat));
            assert forall|i: int| 0 <= i < self.connections.len()
                && routing::visible(user, self.extended_snapshot_at(i), updates_only)
                implies result@.contains(self.extended_snapshot_at(i).recipient) by {
                let j = choose|j: int| 0 <= j < ids.len() && ids@[j] == i;
                assert(snapshot@[j] == self.extended_snapshot_at(i));
                assert(routing::visible(user, snapshot@[j], updates_only));
                assert(result@.contains(snapshot@[j].recipient));
            }
            assert forall|r: int| #![trigger result@[r]] 0 <= r < result.len() implies
                result@[r].key.id.0 < self.connections.len()
                && result@[r] == self.extended_snapshot_at(result@[r].key.id.0 as int).recipient
                && routing::visible(user, self.extended_snapshot_at(result@[r].key.id.0 as int), updates_only) by {
                let i = choose|i: int| #![auto] 0 <= i < snapshot.len()
                    && result@[r] == snapshot@[i].recipient && routing::visible(user, snapshot@[i], updates_only);
                assert(result@[r].key.id.0 == ids@[i]);
            }
        }
        result
    }

    /// Complete current ready peers; capabilities alone never imply readiness.
    pub fn discover(&self, user: UserId) -> (result: Vec<Recipient>)
        requires self.well_formed(),
        ensures result@.no_duplicates(),
            forall|r: int| #![trigger result@[r]] 0 <= r < result.len() ==>
                result@[r].key.id.0 < self.connections_spec().len()
                && result@[r] == self.extended_snapshot_at(result@[r].key.id.0 as int).recipient
                && routing::visible(user, self.extended_snapshot_at(result@[r].key.id.0 as int), false),
            forall|i: int| 0 <= i < self.connections_spec().len()
                && routing::visible(user, self.extended_snapshot_at(i), false)
                ==> result@.contains(self.extended_snapshot_at(i).recipient),
    { self.discovery(user, false) }

    /// Tokens authorizing control-update destinations, not clipboard recipients.
    /// The adapter binds each token to immutable snapshot bytes and its revision.
    pub fn recipient_updates(&self, user: UserId) -> (result: Vec<Recipient>)
        requires self.well_formed(),
        ensures result@.no_duplicates(),
            forall|r: int| #![trigger result@[r]] 0 <= r < result.len() ==>
                self.update_current(result@[r])
                && self.connections_spec()[result@[r].key.id.0 as int].user == user,
            forall|i: int| 0 <= i < self.connections_spec().len()
                && routing::visible(user, self.extended_snapshot_at(i), true)
                ==> result@.contains(self.extended_snapshot_at(i).recipient),
    { self.discovery(user, true) }

    pub fn recipient_update_is_current(&self, recipient: &Recipient) -> (result: bool)
        requires self.well_formed(),
        ensures result == self.update_current(*recipient),
    {
        if self.key_status(recipient.key) != Status::Applied { return false; }
        let c = self.connections[recipient.key.id.0];
        c.login.0 == recipient.login.0 && c.capabilities.recipient_updates
            && c.capabilities.binary == recipient.binary && self.has_subscription(recipient.key)
    }

    /// Explicit targets preserve exact connection generations. Duplicate targets
    /// cannot duplicate effects; target membership never bypasses current policy.
    pub fn publish_targeted(&self, sender: ConnectionKey, message: MessageId,
        content_size: Option<u64>, targets: &[ConnectionKey], kind: DeliveryKind) -> (effects: Vec<Effect>)
        requires self.well_formed(),
        ensures
            forall|a: int, b: int| #![trigger effects@[a], effects@[b]] 0 <= a < b < effects.len() ==>
                match (effects@[a], effects@[b]) {
                    (Effect::Deliver(x), Effect::Deliver(y)) => x.target.id != y.target.id,
                    _ => false,
                },
            forall|i: int| #![trigger effects@[i]] 0 <= i < effects.len() ==> match effects@[i] {
                Effect::Deliver(d) => self.deliverable(d) && d.sender == sender
                    && d.message == message && d.content_size == content_size && d.kind == kind
                    && kind != DeliveryKind::LegacyJson && targets@.contains(d.target),
                _ => false,
            },
            self.live(sender) ==> forall|i: int| 0 <= i < self.connections_spec().len()
                && routing::eligible(self.extended_policy(sender, content_size, kind), self.extended_snapshot_at(i))
                && targets@.contains(self.extended_snapshot_at(i).recipient.key)
                ==> exists|j: int| #![trigger effects@[j]] 0 <= j < effects.len() && match effects@[j] {
                    Effect::Deliver(d) => d.target.id.0 == i, _ => false,
                },
            !self.live(sender) ==> effects.len() == 0,
    {
        let mut effects = Vec::new();
        if self.key_status(sender) != Status::Applied { return effects; }
        let origin = self.connections[sender.id.0];
        let policy = Policy { sender, user: origin.user, sender_live: true,
            sender_binary: origin.capabilities.binary, no_self_echo: origin.no_self_echo,
            content_size, kind };
        let ids = self.targeted_ids(targets);
        let snapshot = self.extended_snapshot(ids.as_slice());
        let selected = routing::select_targeted_recipients(&policy, snapshot.as_slice(), targets);
        let mut i = 0;
        while i < selected.len()
            invariant self.well_formed(), i <= selected.len(), effects.len() == i,
                self.live(sender), policy == self.extended_policy(sender, content_size, kind),
                origin == self.connections@[sender.id.0 as int], snapshot.len() == ids.len(),
                forall|j: int| 0 <= j < ids.len() ==> ids@[j] < self.connections.len(),
                forall|j: int| #![trigger snapshot@[j]] 0 <= j < snapshot.len() ==> snapshot@[j] == self.extended_snapshot_at(ids@[j] as int),
                routing::sound_prefix(policy, snapshot@, targets@, selected@, snapshot.len() as nat),
                routing::complete(policy, snapshot@, targets@, selected@), selected@.no_duplicates(),
                forall|j: int| #![trigger effects@[j]] 0 <= j < effects.len() ==> match effects@[j] {
                    Effect::Deliver(d) => self.deliverable(d) && d.sender == sender
                        && d.message == message && d.content_size == content_size && d.kind == kind
                        && kind != DeliveryKind::LegacyJson && targets@.contains(d.target)
                        && d.target == selected@[j].key && d.target_login == selected@[j].login,
                    _ => false,
                },
            decreases selected.len() - i,
        {
            let target = selected[i];
            proof {
                let witness = choose|j: int| #![auto] 0 <= j < snapshot.len()
                    && target == snapshot@[j].recipient && routing::eligible(policy, snapshot@[j])
                    && routing::requested(targets@, snapshot@[j].recipient.key);
                assert(target.key.id.0 == ids@[witness]);
                assert(routing::eligible(policy, self.extended_snapshot_at(target.key.id.0 as int)));
            }
            let delivery = Delivery { sender, sender_login: origin.login, target: target.key,
                target_login: target.login, message, content_size, kind };
            proof { assert(self.deliverable(delivery)); } // TARGETED_PUBLISH_AUTHORIZED
            effects.push(Effect::Deliver(delivery));
            i += 1;
        }
        proof {
            assert forall|k: int| 0 <= k < self.connections.len()
                && routing::eligible(self.extended_policy(sender, content_size, kind), self.extended_snapshot_at(k))
                && targets@.contains(self.extended_snapshot_at(k).recipient.key)
                implies exists|j: int| #![trigger effects@[j]] 0 <= j < effects.len() && match effects@[j] {
                    Effect::Deliver(d) => d.target.id.0 == k, _ => false,
                } by {
                let q = choose|q: int| 0 <= q < ids.len() && ids@[q] == k;
                assert(snapshot@[q] == self.extended_snapshot_at(k));
                assert(selected@.contains(snapshot@[q].recipient));
                let j = choose|j: int| 0 <= j < selected.len() && selected@[j] == snapshot@[q].recipient;
                assert(match effects@[j] { Effect::Deliver(d) => d.target.id.0 == k, _ => false });
            }
            assert forall|a: int, b: int| #![trigger effects@[a], effects@[b]] 0 <= a < b < effects.len()
                implies match (effects@[a], effects@[b]) {
                    (Effect::Deliver(x), Effect::Deliver(y)) => x.target.id != y.target.id, _ => false,
                } by {
                let ja = choose|j: int| #![auto] 0 <= j < snapshot.len()
                    && selected@[a] == snapshot@[j].recipient && routing::eligible(policy, snapshot@[j])
                    && routing::requested(targets@, snapshot@[j].recipient.key);
                let jb = choose|j: int| #![auto] 0 <= j < snapshot.len()
                    && selected@[b] == snapshot@[j].recipient && routing::eligible(policy, snapshot@[j])
                    && routing::requested(targets@, snapshot@[j].recipient.key);
                assert(ids@[ja] != ids@[jb]);
            }
        }
        effects
    }

    /// The message handle is bound to immutable opaque bytes by the adapter.
    pub fn publish(&self, sender: ConnectionKey, message: MessageId, content_size: Option<u64>) -> (effects: Vec<Effect>)
        requires self.well_formed(),
        ensures
            forall|a: int, b: int| #![trigger effects@[a], effects@[b]] 0 <= a < b < effects.len() ==>
                match (effects@[a], effects@[b]) {
                    (Effect::Deliver(x), Effect::Deliver(y)) => x.target.id != y.target.id,
                    _ => false,
                },
            forall|i: int| #![trigger effects@[i]] 0 <= i < effects.len() ==> match effects@[i] {
                Effect::Deliver(d) => self.deliverable(d) && d.sender == sender
                    && d.message == message && d.content_size == content_size && d.kind == DeliveryKind::LegacyJson,
                _ => false,
            },
            self.live(sender) ==> forall|i: int| 0 <= i < self.connections_spec().len()
                && recipients::eligible(self.publish_policy(sender, content_size), self.snapshot_at(i))
                ==> exists|j: int| #![trigger effects@[j]] 0 <= j < effects.len() && match effects@[j] {
                    Effect::Deliver(d) => d.target.id.0 == i,
                    _ => false,
                },
            !self.live(sender) ==> effects.len() == 0,
    {
        let mut effects = Vec::new();
        if self.key_status(sender) != Status::Applied { return effects; }
        let origin = self.connections[sender.id.0];
        let policy = LegacyPublish { user_id: origin.user.0, sender_id: sender.id.0 as u64,
            sender_login_valid: self.logins[origin.login.0].valid, no_self_echo: origin.no_self_echo, content_size };
        let snapshot = self.snapshot(origin.user.0);
        let selected = recipients::select_legacy_recipients(&policy, snapshot.as_slice());
        let mut i = 0;
        while i < selected.len()
            invariant self.well_formed(), i <= selected.len(), effects.len() == i,
                policy == self.publish_policy(sender, content_size), self.live(sender),
                origin == self.connections@[sender.id.0 as int],
                forall|j: int| #![trigger snapshot@[j]] 0 <= j < snapshot.len() ==>
                    snapshot@[j].id < self.connections.len() && snapshot@[j] == self.snapshot_at(snapshot@[j].id as int),
                recipients::sound(policy, snapshot@, selected@),
                recipients::complete(policy, snapshot@, selected@), selected@.no_duplicates(),
                forall|j: int| #![trigger effects@[j]] 0 <= j < effects.len() ==> match effects@[j] {
                    Effect::Deliver(d) => self.deliverable(d) && d.sender == sender
                        && d.message == message && d.content_size == content_size && d.kind == DeliveryKind::LegacyJson
                        && d.target.id.0 == selected@[j],
                    _ => false,
                },
            decreases selected.len() - i,
        {
            let raw = selected[i];
            proof {
                let witness = choose|j: int| 0 <= j < snapshot.len()
                    && raw == snapshot@[j].id && recipients::eligible(policy, snapshot@[j]);
                assert(raw == snapshot@[witness].id);
                assert(raw < self.connections.len());
                assert(recipients::eligible(policy, self.snapshot_at(raw as int)));
            }
            let id = raw as usize;
            let target = self.connections[id];
            let delivery = Delivery { sender, sender_login: origin.login,
                target: ConnectionKey { id: ConnectionId(id), generation: target.generation },
                target_login: target.login, message, content_size, kind: DeliveryKind::LegacyJson };
            proof { assert(self.deliverable(delivery)); } // PUBLISH_AUTHORIZED
            effects.push(Effect::Deliver(delivery));
            i += 1;
        }
        proof {
            assert forall|k: int| 0 <= k < self.connections.len()
                && recipients::eligible(self.publish_policy(sender, content_size), self.snapshot_at(k))
                implies exists|j: int| #![trigger effects@[j]] 0 <= j < effects.len() && match effects@[j] {
                    Effect::Deliver(d) => d.target.id.0 == k, _ => false,
                } by {
                let q = choose|q: int| 0 <= q < snapshot.len() && snapshot@[q] == self.snapshot_at(k);
                assert(recipients::eligible(policy, snapshot@[q]));
                assert(selected@.contains(k as u64));
                let j = choose|j: int| 0 <= j < selected.len() && selected@[j] == k as u64;
                assert(match effects@[j] { Effect::Deliver(d) => d.target.id.0 == k, _ => false });
            }
        }
        effects
    }

    /// Admission check only. The adapter must serialize this check with write admission/revocation.
    pub fn delivery_is_current(&self, delivery: &Delivery) -> (result: bool)
        requires self.well_formed(),
        ensures result == self.deliverable(*delivery),
    {
        if self.key_status(delivery.sender) != Status::Applied
            || self.key_status(delivery.target) != Status::Applied { return false; }
        let sender = self.connections[delivery.sender.id.0];
        let target = self.connections[delivery.target.id.0];
        if sender.login.0 != delivery.sender_login.0 || target.login.0 != delivery.target_login.0 { return false; }
        if delivery.kind != DeliveryKind::LegacyJson {
            let policy = Policy { sender: delivery.sender, user: sender.user, sender_live: true,
                sender_binary: sender.capabilities.binary, no_self_echo: sender.no_self_echo,
                content_size: delivery.content_size, kind: delivery.kind };
            let snapshot = self.extended_snapshot_one(delivery.target.id.0);
            return routing::is_eligible(&policy, &snapshot);
        }
        let same = delivery.sender.id.0 == delivery.target.id.0;
        let limit_ok = match (delivery.content_size, target.receive_limit) {
            (Some(size), Some(limit)) => size <= limit,
            _ => true,
        };
        sender.user.0 == target.user.0 && self.has_subscription(delivery.target)
            && (!same || !sender.no_self_echo) && (same || limit_ok)
    }
}

} // verus!

#[cfg(test)]
mod index_tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::{BTreeMap, BTreeSet};

    fn key(id: usize, generation: u64) -> ConnectionKey {
        ConnectionKey {
            id: ConnectionId(id),
            generation: Generation(generation),
        }
    }

    fn populated(users: usize) -> Core {
        let mut core = Core::new();
        for u in 0..users {
            let login = core
                .register_login(UserId(u as u64), AuthEventId(u as u64))
                .id
                .unwrap();
            for d in 0..4 {
                let k = key(u * 4 + d, 0);
                core.connect_with_capabilities(
                    login,
                    k,
                    d == 0,
                    Some(16),
                    Capabilities {
                        binary: true,
                        recipient_updates: true,
                    },
                );
                core.subscribe(k, SubscriptionId(0));
            }
        }
        core
    }

    fn check_indices(core: &Core) {
        let mut expected = BTreeMap::<u64, BTreeSet<usize>>::new();
        for (id, c) in core.connections.iter().enumerate() {
            if c.open {
                expected.entry(c.user.0).or_default().insert(id);
            }
            assert_eq!(
                core.subscribed[id],
                core.subscriptions
                    .iter()
                    .any(|s| s.active && s.connection == key(id, c.generation.0))
            );
        }
        assert_eq!(core.subscribed.len(), core.connections.len());
        let actual: BTreeMap<_, _> = core
            .by_user
            .iter()
            .map(|(&u, ids)| {
                let unique: BTreeSet<_> = ids.iter().copied().collect();
                assert_eq!(unique.len(), ids.len());
                assert!(!ids.is_empty());
                (u, unique)
            })
            .collect();
        assert_eq!(actual, expected);
    }

    // A deliberately global, plain reference model, independent of the indexed
    // selectors and their spec predicates. The historical facts are the oracle.
    fn expected(
        core: &Core,
        sender: ConnectionKey,
        targets: Option<&[ConnectionKey]>,
        kind: DeliveryKind,
        size: u64,
    ) -> BTreeSet<usize> {
        let origin = &core.connections[sender.id.0];
        if !origin.open
            || origin.generation != sender.generation
            || !core.logins[origin.login.0].valid
        {
            return BTreeSet::new();
        }
        core.connections
            .iter()
            .enumerate()
            .filter_map(|(id, c)| {
                let k = key(id, c.generation.0);
                let ready = core
                    .subscriptions
                    .iter()
                    .any(|s| s.active && s.connection == k);
                let same = k == sender;
                let mode = match kind {
                    DeliveryKind::LegacyJson => !same || !origin.no_self_echo,
                    DeliveryKind::TargetedJson => {
                        origin.capabilities.binary && (!same || !origin.no_self_echo)
                    }
                    DeliveryKind::Ccb1 => {
                        origin.capabilities.binary && c.capabilities.binary && !same
                    }
                };
                (c.open
                    && core.logins[c.login.0].valid
                    && c.user == origin.user
                    && ready
                    && mode
                    && targets.is_none_or(|ts| ts.contains(&k))
                    && (same && kind != DeliveryKind::Ccb1
                        || c.receive_limit.is_none_or(|limit| size <= limit)))
                .then_some(id)
            })
            .collect()
    }

    fn compare(core: &Core, sender: ConnectionKey, targets: &[ConnectionKey], size: u64) {
        for kind in [
            DeliveryKind::LegacyJson,
            DeliveryKind::TargetedJson,
            DeliveryKind::Ccb1,
        ] {
            let (effects, requested) = if kind == DeliveryKind::LegacyJson {
                (core.publish(sender, MessageId(1), Some(size)), None)
            } else {
                (
                    core.publish_targeted(sender, MessageId(1), Some(size), targets, kind),
                    Some(targets),
                )
            };
            let actual: BTreeSet<_> = effects
                .iter()
                .map(|e| {
                    let Effect::Deliver(d) = e else {
                        panic!("unexpected close")
                    };
                    assert!(core.delivery_is_current(d));
                    d.target.id.0
                })
                .collect();
            assert_eq!(actual.len(), effects.len());
            assert_eq!(actual, expected(core, sender, requested, kind, size));
        }
    }

    #[test]
    fn candidate_counts_are_independent_of_foreign_connections_and_history() {
        for users in [1, 16, 64, 256] {
            let mut core = populated(users);
            let targets = [
                key(1, 0),
                key(2, 0),
                key(3, 0),
                key(1, 0),
                key(2, 99),
                key(usize::MAX, 0),
            ];
            assert_eq!(core.user_connections(0).len(), 4);
            assert_eq!(core.snapshot(0).len(), 4);
            assert_eq!(core.targeted_ids(&targets).len(), 3);
            compare(&core, key(0, 0), &targets, 16);
            for id in 4..users * 4 {
                core.disconnect(key(id, 0));
            }
            check_indices(&core);
            assert_eq!(core.by_user.len(), 1);
            assert_eq!(core.snapshot(0).len(), 4);
            assert_eq!(core.targeted_ids(&targets).len(), 3);
            compare(&core, key(0, 0), &targets, 16);
            core.revoke_user(UserId(0));
            assert!(core.by_user.is_empty());
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn indices_and_global_reference_agree_after_lifecycle(
            commands in prop::collection::vec((0u8..7, 0usize..64, 0u64..8, any::<bool>()), 1..100)
        ) {
            let mut core = populated(16);
            for (action, id, sub, flag) in commands {
                let c = core.connections[id];
                let k = key(id, c.generation.0);
                match action {
                    0 => { core.subscribe(k, SubscriptionId(sub)); },
                    1 => { core.unsubscribe(k, SubscriptionId(sub)); },
                    2 => { core.disconnect(k); },
                    3 => { core.connect_with_capabilities(c.login, key(id, c.generation.0 + 1), flag, Some(sub), Capabilities { binary: flag, recipient_updates: !flag }); },
                    4 => { core.revoke_login(c.login); },
                    5 => { core.revoke_user(c.user); },
                    _ => { core.disconnect(key(id, c.generation.0.saturating_sub(1))); },
                }
                check_indices(&core);
                let targets = [k, k, key(id, c.generation.0 + 1), key(0, 0), key(63, 0), key(usize::MAX, 0)];
                compare(&core, key(0, core.connections[0].generation.0), &targets, sub);
                compare(&core, k, &targets, sub);
            }
        }
    }
}
