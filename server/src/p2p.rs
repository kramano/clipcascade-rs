//! Independent synchronous P2P state. See docs/p2p-core.md for adapter obligations.
use vstd::prelude::*;

verus! {
broadcast use vstd::seq_lib::group_seq_properties;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Key {
    pub connection: u64,
    pub generation: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Login {
    pub user: u64,
    pub event: u64,
    pub valid: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Peer {
    pub key: Key,
    pub login: usize,
    pub user: u64,
    pub uuid: u128,
    pub live: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub enum Kind { Offer, Answer, IceCandidate, Unknown }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Delivery {
    pub sender: Key,
    pub target: Key,
    pub kind: Kind,
    /// Immutable original JSON, including untrusted fromPeerId, owned by adapter.
    pub payload: u64,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    AssignedId { target: Key, uuid: u128 },
    PeerList { target: Key, peers: Vec<Peer> },
    Close(Key),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Limits {
    pub global: Option<usize>,
    pub per_user: Option<usize>,
}

pub fn below(count: usize, cap: Option<usize>) -> (ok: bool)
    ensures ok == (match cap { None => true, Some(n) => count < n }),
{
    match cap { None => true, Some(n) => count < n }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Core {
    logins: Vec<Login>,
    peers: Vec<Peer>,
}

impl Default for Core {
    fn default() -> (s: Self) ensures s.well_formed(), s.peers_spec().len() == 0 { Self::new() }
}

impl Core {
    pub closed spec fn peers_spec(&self) -> Seq<Peer> { self.peers@ }
    pub closed spec fn logins_spec(&self) -> Seq<Login> { self.logins@ }
    pub closed spec fn well_formed(&self) -> bool {
        &&& (forall|i: int, j: int| #![trigger self.logins@[i], self.logins@[j]]
            0 <= i < j < self.logins.len() ==> self.logins@[i].event != self.logins@[j].event)
        &&& (forall|i: int| #![trigger self.peers@[i]] 0 <= i < self.peers.len() ==> {
            let p = self.peers@[i];
            &&& p.key.generation == i
            &&& p.login < self.logins.len()
            &&& p.user == self.logins@[p.login as int].user
            &&& (p.live ==> self.logins@[p.login as int].valid)
        })
        &&& (forall|i: int, j: int| #![trigger self.peers@[i], self.peers@[j]]
            0 <= i < j < self.peers.len() ==> self.peers@[i].uuid != self.peers@[j].uuid
                && (self.peers@[i].live && self.peers@[j].live ==>
                    self.peers@[i].key.connection != self.peers@[j].key.connection))
    }
    pub closed spec fn live(&self, k: Key) -> bool {
        k.generation < self.peers.len() && self.peers@[k.generation as int].key == k
            && self.peers@[k.generation as int].live
    }
    pub closed spec fn eligible(&self, sender: Key, uuid: u128, p: Peer) -> bool {
        self.live(sender) && p.live && p.uuid == uuid
            && p.user == self.peers@[sender.generation as int].user
    }
    pub fn new() -> (s: Self)
        ensures s.well_formed(), s.peers_spec().len() == 0, s.logins_spec().len() == 0,
    { Self { logins: Vec::new(), peers: Vec::new() } }
    pub fn peers(&self) -> (p: &[Peer]) ensures p@ == self.peers_spec() { self.peers.as_slice() }
    pub fn logins(&self) -> (p: &[Login]) ensures p@ == self.logins_spec() { self.logins.as_slice() }
    pub fn is_live(&self, k: Key) -> (ok: bool)
        ensures ok == self.live(k),
    {
        k.generation < self.peers.len() && self.peers[k.generation].key == k
            && self.peers[k.generation].live
    }

    /// Only call after authoritative authentication, serialized against revocation.
    pub fn register_login(&mut self, user: u64, event: u64) -> (id: Option<usize>)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).peers_spec() == old(self).peers_spec(),
            forall|j: int| 0 <= j < old(self).logins_spec().len() ==>
                final(self).logins_spec()[j] == old(self).logins_spec()[j],
            match id { Some(i) => i < final(self).logins_spec().len()
                && final(self).logins_spec()[i as int] == Login { user, event, valid: true },
                None => *final(self) == *old(self) },
    {
        let mut i = 0;
        while i < self.logins.len()
            invariant *self == *old(self), self.well_formed(), i <= self.logins.len(),
                forall|j: int| 0 <= j < i ==> self.logins@[j].event != event,
            decreases self.logins.len() - i,
        {
            let l = self.logins[i];
            if l.event == event { return if l.user == user && l.valid { Some(i) } else { None }; }
            i += 1;
        }
        if self.logins.len() == usize::MAX { return None; }
        let id = self.logins.len();
        self.logins.push(Login { user, event, valid: true });
        Some(id)
    }

    pub fn snapshot(&self, user: u64) -> (out: Vec<Peer>)
        requires self.well_formed(),
        ensures out@.no_duplicates(), out.len() <= self.peers_spec().len(),
            forall|p: Peer| #[trigger] out@.contains(p) ==
                (self.peers_spec().contains(p) && p.live && p.user == user),
    {
        let mut out: Vec<Peer> = Vec::new();
        let mut i = 0;
        while i < self.peers.len()
            invariant self.well_formed(), i <= self.peers.len(), out.len() <= i,
                out@.no_duplicates(),
                forall|p: Peer| #[trigger] out@.contains(p) ==
                    (p.live && p.user == user && exists|j: int| 0 <= j < i && self.peers@[j] == p),
            decreases self.peers.len() - i,
        {
            let p = self.peers[i];
            if p.live && p.user == user {
                proof {
                    assert(!out@.contains(p)) by {
                        if out@.contains(p) {
                            let j = choose|j: int| 0 <= j < i && self.peers@[j] == p;
                            assert(self.peers@[j].key.generation == j);
                        }
                    }
                }
                out.push(p);
            }
            i += 1;
        }
        out
    }

    pub fn count(&self, user: Option<u64>) -> (n: usize)
        ensures n <= self.peers_spec().len(),
            n as int == match user {
                None => self.peers_spec().filter(|p: Peer| p.live).len(),
                Some(u) => self.peers_spec().filter(|p: Peer| p.live && p.user == u).len(),
            },
    {
        let mut n = 0;
        let mut i = 0;
        while i < self.peers.len()
            invariant i <= self.peers.len(), n <= i,
                n as int == self.peers@.take(i as int).filter(|p: Peer| p.live && (user.is_none() || user == Some(p.user))).len(),
            decreases self.peers.len() - i,
        {
            let p = self.peers[i];
            if p.live && (user.is_none() || user == Some(p.user)) { n += 1; }
            proof {
                assert(self.peers@.take(i as int + 1) == self.peers@.take(i as int).push(p));
                self.peers@.take(i as int).lemma_filter_push(p, |p: Peer| p.live && (user.is_none() || user == Some(p.user)));
            }
            i += 1;
        }
        proof {
            assert(self.peers@.take(self.peers.len() as int) == self.peers@);
            match user {
                None => assert((|p: Peer| p.live && (user.is_none() || user == Some(p.user))) =~= (|p: Peer| p.live)),
                Some(u) => assert((|p: Peer| p.live && (user.is_none() || user == Some(p.user))) =~= (|p: Peer| p.live && p.user == u)),
            }
        }
        n
    }

    /// Refuses reused UUIDs and simultaneous use of an adapter connection ID.
    pub fn connect(&mut self, login: usize, connection: u64, uuid: u128, limits: Limits) -> (key: Option<Key>)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).logins_spec() == old(self).logins_spec(),
            match key {
                None => *final(self) == *old(self),
                Some(k) => k == Key { connection, generation: old(self).peers_spec().len() as usize }
                    && final(self).live(k)
                    && final(self).peers_spec() == old(self).peers_spec().push(Peer {
                        key: k, login, user: old(self).logins_spec()[login as int].user, uuid, live: true })
                    && (match limits.global { None => true, Some(n) =>
                        final(self).peers_spec().filter(|p: Peer| p.live).len() <= n })
                    && (match limits.per_user { None => true, Some(n) =>
                        final(self).peers_spec().filter(|p: Peer| p.live && p.user == old(self).logins_spec()[login as int].user).len() <= n }),
            },
    {
        if login >= self.logins.len() || !self.logins[login].valid || self.peers.len() == usize::MAX { return None; }
        let user = self.logins[login].user;
        if !below(self.count(None), limits.global) || !below(self.count(Some(user)), limits.per_user) { return None; }
        let mut i = 0;
        while i < self.peers.len()
            invariant *self == *old(self), self.well_formed(), i <= self.peers.len(),
                login < self.logins.len(), self.logins@[login as int].valid, user == self.logins@[login as int].user,
                self.peers.len() < usize::MAX,
                limits.global.is_some() ==> self.peers@.filter(|p: Peer| p.live).len() < limits.global.unwrap(),
                limits.per_user.is_some() ==> self.peers@.filter(|p: Peer| p.live && p.user == user).len() < limits.per_user.unwrap(),
                forall|j: int| 0 <= j < i ==> self.peers@[j].uuid != uuid
                    && (!self.peers@[j].live || self.peers@[j].key.connection != connection),
            decreases self.peers.len() - i,
        {
            let p = self.peers[i];
            if p.uuid == uuid || (p.live && p.key.connection == connection) { return None; }
            i += 1;
        }
        let key = Key { connection, generation: self.peers.len() };
        let p = Peer { key, login, user, uuid, live: true };
        proof {
            self.peers@.lemma_filter_push(p, |p: Peer| p.live);
            self.peers@.lemma_filter_push(p, |p: Peer| p.live && p.user == user);
        }
        self.peers.push(p);
        proof { assert(self.well_formed()); } // P2P_UNIQUENESS
        Some(key)
    }

    pub fn disconnect(&mut self, key: Key) -> (changed: bool)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).logins_spec() == old(self).logins_spec(),
            changed == old(self).live(key), !final(self).live(key),
            !changed ==> *final(self) == *old(self),
            final(self).peers_spec().len() == old(self).peers_spec().len(),
            forall|i: int| 0 <= i < old(self).peers_spec().len() ==> final(self).peers_spec()[i] ==
                (if changed && i == key.generation { Peer { live: false, ..old(self).peers_spec()[i] } } else { old(self).peers_spec()[i] }),
    {
        if !self.is_live(key) { return false; }
        let p = self.peers[key.generation];
        self.peers.set(key.generation, Peer { live: false, ..p });
        true
    }

    pub fn revoke_login(&mut self, login: usize)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).peers_spec().len() == old(self).peers_spec().len(),
            final(self).logins_spec().len() == old(self).logins_spec().len(),
            forall|i: int| 0 <= i < final(self).logins_spec().len() ==> final(self).logins_spec()[i] ==
                (if i == login { Login { valid: false, ..old(self).logins_spec()[i] } } else { old(self).logins_spec()[i] }),
            forall|i: int| 0 <= i < final(self).peers_spec().len() ==> final(self).peers_spec()[i] ==
                (if old(self).peers_spec()[i].login == login { Peer { live: false, ..old(self).peers_spec()[i] } } else { old(self).peers_spec()[i] }),
    {
        if login >= self.logins.len() { return; }
        let mut i = 0;
        while i < self.peers.len()
            invariant self.well_formed(), self.logins == old(self).logins, i <= self.peers.len(),
                self.peers.len() == old(self).peers.len(),
                forall|j: int| 0 <= j < self.peers.len() ==> self.peers@[j] ==
                    (if j < i && old(self).peers@[j].login == login { Peer { live: false, ..old(self).peers@[j] } } else { old(self).peers@[j] }),
            decreases self.peers.len() - i,
        {
            let p = self.peers[i];
            if p.login == login { self.peers.set(i, Peer { live: false, ..p }); }
            i += 1;
        }
        let l = self.logins[login];
        self.logins.set(login, Login { valid: false, ..l });
    }

    pub fn revoke_user(&mut self, user: u64)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).peers_spec().len() == old(self).peers_spec().len(),
            final(self).logins_spec().len() == old(self).logins_spec().len(),
            forall|j: int| 0 <= j < final(self).logins_spec().len() ==> final(self).logins_spec()[j] ==
                (if old(self).logins_spec()[j].user == user { Login { valid: false, ..old(self).logins_spec()[j] } } else { old(self).logins_spec()[j] }),
            forall|j: int| 0 <= j < final(self).peers_spec().len() ==> final(self).peers_spec()[j] ==
                (if old(self).peers_spec()[j].user == user { Peer { live: false, ..old(self).peers_spec()[j] } } else { old(self).peers_spec()[j] }),
    {
        let mut i = 0;
        while i < self.logins.len()
            invariant self.well_formed(), i <= self.logins.len(), self.logins.len() == old(self).logins.len(),
                self.peers.len() == old(self).peers.len(),
                forall|j: int| 0 <= j < self.logins.len() ==> self.logins@[j] ==
                    (if j < i && old(self).logins@[j].user == user { Login { valid: false, ..old(self).logins@[j] } } else { old(self).logins@[j] }),
                forall|j: int| 0 <= j < self.peers.len() ==> self.peers@[j] ==
                    (if old(self).peers@[j].login < i && old(self).peers@[j].user == user { Peer { live: false, ..old(self).peers@[j] } } else { old(self).peers@[j] }),
            decreases self.logins.len() - i,
        {
            if self.logins[i].user == user { self.revoke_login(i); }
            i += 1;
        }
    }

    pub fn route(&self, sender: Key, target: u128, kind: Kind, payload: u64) -> (d: Option<Delivery>)
        requires self.well_formed(),
        ensures match d {
            Some(d) => d.sender == sender && d.kind == kind && d.payload == payload
                && kind != Kind::Unknown && self.live(d.target)
                && self.eligible(sender, target, self.peers_spec()[d.target.generation as int]),
            None => kind == Kind::Unknown || !exists|i: int| 0 <= i < self.peers_spec().len()
                && self.eligible(sender, target, self.peers_spec()[i]),
        },
    {
        if kind == Kind::Unknown || !self.is_live(sender) { return None; }
        let user = self.peers[sender.generation].user;
        let mut i = 0;
        while i < self.peers.len()
            invariant self.well_formed(), i <= self.peers.len(), self.live(sender), kind != Kind::Unknown,
                user == self.peers@[sender.generation as int].user,
                forall|j: int| 0 <= j < i ==> !self.eligible(sender, target, self.peers@[j]),
            decreases self.peers.len() - i,
        {
            let p = self.peers[i];
            if p.live && p.user == user && p.uuid == target {
                return Some(Delivery { sender, target: p.key, kind, payload });
            }
            i += 1;
        }
        None
    }

    pub fn delivery_is_current(&self, d: &Delivery) -> (ok: bool)
        ensures ok == (self.live(d.sender) && self.live(d.target) && d.kind != Kind::Unknown
            && self.peers_spec()[d.sender.generation as int].user == self.peers_spec()[d.target.generation as int].user),
    {
        self.is_live(d.sender) && self.is_live(d.target) && d.kind != Kind::Unknown
            && self.peers[d.sender.generation].user == self.peers[d.target.generation].user
    }

    /// Ordered join effects. The caller executes them through its bounded writer.
    pub fn join(&mut self, login: usize, connection: u64, uuid: u128, limits: Limits)
        -> (result: (Option<Key>, Vec<Effect>))
        requires old(self).well_formed(),
        ensures final(self).well_formed(),
            match result.0 {
                None => result.1.len() == 0 && *final(self) == *old(self),
                Some(k) => final(self).live(k) && result.1.len() > 0
                    && match result.1@[0] { Effect::AssignedId { target, uuid: id } => target == k && id == uuid, _ => false },
            },
    {
        let mut effects = Vec::new();
        let key = self.connect(login, connection, uuid, limits);
        if let Some(k) = key {
            effects.push(Effect::AssignedId { target: k, uuid });
            let user = self.peers[k.generation].user;
            self.append_lists(user, &mut effects);
        }
        (key, effects)
    }

    fn append_lists(&self, user: u64, effects: &mut Vec<Effect>)
        requires self.well_formed(),
        ensures final(effects).len() >= old(effects).len(),
            forall|j: int| 0 <= j < old(effects).len() ==> final(effects)@[j] == old(effects)@[j],
    {
        let peers = self.snapshot(user);
        let mut i = 0;
        while i < peers.len()
            invariant self.well_formed(), i <= peers.len(),
                effects.len() >= old(effects).len(),
                forall|j: int| 0 <= j < old(effects).len() ==> effects@[j] == old(effects)@[j],
            decreases peers.len() - i,
        {
            effects.push(Effect::PeerList { target: peers[i].key, peers: self.snapshot(user) });
            i += 1;
        }
    }

    /// Stale callbacks return no effects. Close precedes the survivor snapshot.
    pub fn leave(&mut self, key: Key) -> (effects: Vec<Effect>)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), !final(self).live(key),
            !old(self).live(key) ==> *final(self) == *old(self) && effects.len() == 0,
    {
        let mut effects = Vec::new();
        if !self.is_live(key) { return effects; }
        let user = self.peers[key.generation].user;
        self.disconnect(key);
        effects.push(Effect::Close(key));
        self.append_lists(user, &mut effects);
        effects
    }

    fn retired_effects(&self, before: &[Peer], user: u64) -> (effects: Vec<Effect>)
        requires self.well_formed(),
    {
        let mut effects = Vec::new();
        let mut i = 0;
        while i < before.len()
            invariant self.well_formed(), i <= before.len(),
            decreases before.len() - i,
        {
            if !self.is_live(before[i].key) { effects.push(Effect::Close(before[i].key)); }
            i += 1;
        }
        if !effects.is_empty() { self.append_lists(user, &mut effects); }
        effects
    }

    pub fn logout(&mut self, login: usize) -> (effects: Vec<Effect>)
        requires old(self).well_formed(),
        ensures final(self).well_formed(),
    {
        if login >= self.logins.len() { return Vec::new(); }
        let user = self.logins[login].user;
        let before = self.snapshot(user);
        self.revoke_login(login);
        self.retired_effects(before.as_slice(), user)
    }

    pub fn revoke(&mut self, user: u64) -> (effects: Vec<Effect>)
        requires old(self).well_formed(),
        ensures final(self).well_formed(),
    {
        let before = self.snapshot(user);
        self.revoke_user(user);
        self.retired_effects(before.as_slice(), user)
    }

}

/// One bucket per live connection; the adapter owns lifecycle and frame ordering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bucket {
    rate: u32,
    credit: u64,
    last_ms: u64,
}
impl Bucket {
    pub closed spec fn valid(&self) -> bool { self.credit <= self.rate as int * 1000 }
    pub closed spec fn rate_spec(&self) -> int { self.rate as int }
    pub closed spec fn credit_spec(&self) -> int { self.credit as int }
    pub closed spec fn time_spec(&self) -> int { self.last_ms as int }
    pub closed spec fn refill(&self, now: u64) -> int {
        if now <= self.last_ms { self.credit as int }
        else { vstd::math::min(self.rate as int * 1000, self.credit as int + (now - self.last_ms) * self.rate as int) }
    }
    pub fn new(rate: u32, now_ms: u64) -> (b: Self)
        ensures b.valid(), b.rate_spec() == rate,
            b.credit_spec() == rate as int * 1000, b.time_spec() == now_ms,
    {
        Self { rate, credit: (rate as u64) * 1000, last_ms: now_ms }
    }
    pub fn available_millitokens(&self) -> (n: u64) ensures n == self.credit_spec() { self.credit }
    pub fn last_ms(&self) -> (n: u64) ensures n == self.time_spec() { self.last_ms }
    /// Zero disables limiting. Empty frames must bypass this method.
    pub fn consume(&mut self, now: u64) -> (allowed: bool)
        requires old(self).valid(),
        ensures final(self).valid(), final(self).rate_spec() == old(self).rate_spec(),
            allowed == (old(self).rate_spec() == 0 || old(self).refill(now) >= 1000),
            final(self).credit_spec() == (if old(self).rate_spec() == 0 { old(self).credit_spec() }
                else { old(self).refill(now) - if allowed { 1000int } else { 0int } }),
            final(self).time_spec() == (if old(self).rate_spec() == 0 || now <= old(self).time_spec() { old(self).time_spec() } else { now as int }),
    {
        if self.rate == 0 { return true; }
        let rate = self.rate as u64;
        let cap = rate * 1000;
        if now > self.last_ms {
            let elapsed = now - self.last_ms;
            if elapsed >= 1000 {
                proof { assert(elapsed as int * rate as int >= cap as int) by(nonlinear_arith)
                    requires elapsed >= 1000, cap == rate * 1000; }
                self.credit = cap;
            } else {
                proof { assert(elapsed as int * rate as int <= u64::MAX) by(nonlinear_arith)
                    requires elapsed < 1000, rate <= u32::MAX; }
                let added = elapsed * rate;
                let remaining = cap - self.credit;
                self.credit = if added >= remaining { cap } else { self.credit + added };
            }
            self.last_ms = now;
        }
        if self.credit >= 1000 {
            self.credit -= 1000;
            true
        } else { false }
    }
}
} // verus!
