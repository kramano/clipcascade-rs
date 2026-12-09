//! Synchronous, bounded login-attempt policy. HTTP login does not yet use it.
//! Keys are collision-free, process-local handles for canonical usernames and IPs.
use vstd::prelude::*;

verus! {
broadcast use vstd::seq_lib::group_seq_properties;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Config {
    pub max_users: usize,
    pub max_ips: usize,
    pub unique_ips: usize,
    pub attempts: u64,
    pub base_seconds: u64,
    pub scale: u64,
    pub retention_seconds: u64,
}
impl Config {
    pub open spec fn valid(self) -> bool {
        self.max_users > 0 && self.max_ips > 0 && self.unique_ips > 0
            && self.attempts > 0 && self.base_seconds > 0 && self.scale > 0
            && self.retention_seconds > 0
    }
    pub fn is_valid(self) -> (ok: bool) ensures ok == self.valid() {
        self.max_users > 0 && self.max_ips > 0 && self.unique_ips > 0
            && self.attempts > 0 && self.base_seconds > 0 && self.scale > 0
            && self.retention_seconds > 0
    }
}

pub open spec fn capped(n: int) -> u64 { if n > u64::MAX { u64::MAX } else { n as u64 } }
pub fn add(a: u64, b: u64) -> (n: u64)
    ensures n == capped(a as int + b as int), n >= a, n >= b,
{
    if b > u64::MAX - a { u64::MAX } else { a + b }
}
pub fn multiply(a: u64, b: u64) -> (n: u64)
    ensures n == capped(a as int * b as int),
{
    assert(0 <= a as int * b as int <= u128::MAX) by (nonlinear_arith)
        requires a <= u64::MAX, b <= u64::MAX;
    let wide = (a as u128) * (b as u128);
    if wide > u64::MAX as u128 { u64::MAX } else { wide as u64 }
}
pub open spec fn locked(deadline: Option<u64>, now: u64) -> bool {
    match deadline { None => false, Some(end) => now <= end }
}
pub fn is_locked(deadline: Option<u64>, now: u64) -> (yes: bool)
    ensures yes == locked(deadline, now),
{
    match deadline { None => false, Some(end) => now <= end }
}
pub fn effective_time(previous: u64, now: u64) -> (t: u64)
    ensures t == if now < previous { previous } else { now }, t >= previous, t >= now,
{
    if now < previous { previous } else { now }
}

/// The next distinct IP crosses the user limit; existing members never do.
pub fn unique_overflow(seen: bool, count: usize, limit: usize) -> (deny: bool)
    ensures deny == (!seen && count >= limit),
{
    !seen && count >= limit
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Ticket { user: u64, ip: u128, serial: u64 }
impl Ticket {
    pub closed spec fn user_key(self) -> u64 { self.user }
    pub closed spec fn ip_key(self) -> u128 { self.ip }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub enum Denial { InvalidConfig, Capacity, Exhausted, UserLocked, IpLocked }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub enum Decision { Allow(Ticket), Deny(Denial) }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct User {
    pub key: u64,
    pub live: bool,
    pub deadline: Option<u64>,
    pub time: u64,
    pub ticket: Option<Ticket>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Ip {
    pub user: u64,
    pub key: u128,
    pub live: bool,
    pub seen: bool,
    pub attempts: u64,
    pub locks: u64,
    pub deadline: Option<u64>,
}

pub open spec fn recorded(ip: Ip, c: Config, now: u64) -> Ip {
    let reached = ip.attempts as int + 1 >= c.attempts;
    let count = capped(ip.locks as int + 1);
    Ip {
        attempts: if reached { 0 } else { capped(ip.attempts as int + 1) },
        locks: if reached { count } else { ip.locks },
        deadline: if reached {
            Some(capped(now as int + capped(capped(c.base_seconds as int * c.scale as int) as int * count as int) as int))
        } else { ip.deadline },
        ..ip
    }
}

/// Record one already-admitted attempt. The threshold attempt itself is allowed.
pub fn record(ip: Ip, c: Config, now: u64) -> (out: Ip)
    requires c.valid(),
    ensures out == recorded(ip, c, now),
        out.user == ip.user, out.key == ip.key, out.live == ip.live,
        out.seen == ip.seen,
        out.attempts == if ip.attempts as int + 1 >= c.attempts { 0 } else { ip.attempts + 1 },
        out.locks == if ip.attempts as int + 1 >= c.attempts { capped(ip.locks as int + 1) } else { ip.locks },
        out.deadline == if ip.attempts as int + 1 >= c.attempts {
            Some(capped(now as int + capped(capped(c.base_seconds as int * c.scale as int) as int
                * capped(ip.locks as int + 1) as int) as int))
        } else { ip.deadline },
{
    let attempts = add(ip.attempts, 1);
    if attempts >= c.attempts {
        let locks = add(ip.locks, 1);
        let duration = multiply(multiply(c.base_seconds, c.scale), locks);
        Ip { attempts: 0, locks, deadline: Some(add(now, duration)), ..ip }
    } else { Ip { attempts, ..ip } }
}

/// Clear deadlines only; preserve escalation and unique-IP membership.
pub fn unlock_ip(ip: Ip) -> (out: Ip)
    ensures out == (Ip { deadline: None, ..ip }),
{
    Ip { deadline: None, ..ip }
}

#[derive(Debug)]
pub struct Core { users: Vec<User>, ips: Vec<Ip>, serial: u64 }
impl Default for Core {
    fn default() -> (s: Self) ensures s.well_formed() { Self::new() }
}
impl Core {
    pub closed spec fn users_spec(&self) -> Seq<User> { self.users@ }
    pub closed spec fn ips_spec(&self) -> Seq<Ip> { self.ips@ }
    pub closed spec fn user_value(&self, user: u64, now: u64) -> User {
        if self.has_user(user) {
            let i = choose|i: int| 0 <= i < self.users.len() && self.users@[i].live && self.users@[i].key == user;
            self.users@[i]
        } else { User { key: user, live: true, deadline: None, time: now, ticket: None } }
    }
    pub closed spec fn ip_value(&self, user: u64, ip: u128) -> Ip {
        if exists|i: int| 0 <= i < self.ips.len() && self.ips@[i].live && self.ips@[i].user == user && self.ips@[i].key == ip {
            let i = choose|i: int| 0 <= i < self.ips.len() && self.ips@[i].live && self.ips@[i].user == user && self.ips@[i].key == ip;
            self.ips@[i]
        } else { Ip { user, key: ip, live: true, seen: false, attempts: 0, locks: 0, deadline: None } }
    }
    pub closed spec fn room_user(&self, user: u64, cap: usize) -> bool {
        self.users.len() < cap || exists|i: int| 0 <= i < self.users.len()
            && (!self.users@[i].live || self.users@[i].key == user)
    }
    pub closed spec fn room_ip(&self, user: u64, ip: u128, cap: usize) -> bool {
        self.ips.len() < cap || exists|i: int| 0 <= i < self.ips.len()
            && (!self.ips@[i].live || (self.ips@[i].user == user && self.ips@[i].key == ip))
    }
    pub closed spec fn permits(&self, c: Config, now: u64, user: u64, ip: u128) -> bool {
        let u = self.user_value(user, now);
        let p = self.ip_value(user, ip);
        let time = if now < u.time { u.time } else { now };
        c.valid() && self.serial < u64::MAX && self.room_user(user, c.max_users)
            && !locked(u.deadline, time) && (p.seen || self.seen_count(user) < c.unique_ips)
            && self.room_ip(user, ip, c.max_ips) && !locked(p.deadline, time)
    }
    pub closed spec fn attempt_time(&self, user: u64, now: u64) -> u64 {
        let previous = self.user_value(user, now).time;
        if now < previous { previous } else { now }
    }
    pub closed spec fn recorded_attempt(&self, c: Config, now: u64, user: u64, ip: u128) -> Ip {
        recorded(Ip { seen: true, ..self.ip_value(user, ip) }, c, self.attempt_time(user, now))
    }
    pub closed spec fn crosses_unique(&self, c: Config, now: u64, user: u64, ip: u128) -> bool {
        c.valid() && self.room_user(user, c.max_users) && self.serial < u64::MAX
            && !locked(self.user_value(user, now).deadline, self.attempt_time(user, now))
            && !self.ip_value(user, ip).seen && self.seen_count(user) >= c.unique_ips
    }
    pub closed spec fn issued(&self, before: &Self, t: Ticket, user: u64, ip: u128) -> bool {
        t.user == user && t.ip == ip && t.serial == before.serial as int + 1 && self.serial == t.serial
    }
    pub closed spec fn current(&self, ticket: Ticket) -> bool {
        exists|j: int| 0 <= j < self.users.len() && self.users@[j].live
            && self.users@[j].key == ticket.user && self.users@[j].ticket == Some(ticket)
    }
    pub closed spec fn isolated(&self, before: &Self, user: u64) -> bool {
        &&& self.users.len() >= before.users.len()
        &&& self.ips.len() >= before.ips.len()
        &&& (forall|j: int| 0 <= j < before.users.len() && before.users@[j].live && before.users@[j].key != user
            ==> self.users@[j] == before.users@[j])
        &&& (forall|j: int| 0 <= j < before.ips.len() && before.ips@[j].live && before.ips@[j].user != user
            ==> self.ips@[j] == before.ips@[j])
    }
    pub closed spec fn removable(&self, c: Config, now: u64, user: u64) -> bool {
        c.valid() && exists|i: int| 0 <= i < self.users.len() && self.users@[i].live && self.users@[i].key == user
            && now as int > self.users@[i].time as int + c.retention_seconds as int
            && !locked(self.users@[i].deadline, now)
            && !(exists|j: int| 0 <= j < self.ips.len() && self.ips@[j].live
                && self.ips@[j].user == user && locked(self.ips@[j].deadline, now))
    }
    pub closed spec fn has_user(&self, user: u64) -> bool {
        exists|i: int| 0 <= i < self.users.len() && self.users@[i].live && self.users@[i].key == user
    }
    pub closed spec fn well_formed(&self) -> bool {
        &&& (forall|i: int| #![trigger self.users@[i]] 0 <= i < self.users.len() ==> match self.users@[i].ticket {
            None => true, Some(t) => t.user == self.users@[i].key && 0 < t.serial <= self.serial,
        })
        &&& (forall|j: int| 0 <= j < self.ips.len() && self.ips@[j].live ==> self.has_user(self.ips@[j].user))
        &&& (forall|i: int, j: int| #![trigger self.users@[i], self.users@[j]]
            0 <= i < j < self.users.len() && self.users@[i].live && self.users@[j].live
            ==> self.users@[i].key != self.users@[j].key)
        &&& (forall|i: int, j: int| #![trigger self.ips@[i], self.ips@[j]]
            0 <= i < j < self.ips.len() && self.ips@[i].live && self.ips@[j].live
            ==> self.ips@[i].user != self.ips@[j].user || self.ips@[i].key != self.ips@[j].key)
    }
    pub fn new() -> (s: Self)
        ensures s.well_formed(), s.users_spec().len() == 0, s.ips_spec().len() == 0,
    { Self { users: Vec::new(), ips: Vec::new(), serial: 0 } }
    pub fn users(&self) -> (out: &[User]) ensures out@ == self.users_spec() { self.users.as_slice() }
    pub fn ips(&self) -> (out: &[Ip]) ensures out@ == self.ips_spec() { self.ips.as_slice() }

    fn user_index(&self, key: u64) -> (out: Option<usize>)
        requires self.well_formed(),
        ensures match out {
            Some(i) => i < self.users.len() && self.users@[i as int].live && self.users@[i as int].key == key,
            None => forall|j: int| 0 <= j < self.users.len() ==> !self.users@[j].live || self.users@[j].key != key,
        },
    {
        let mut i = 0;
        while i < self.users.len()
            invariant i <= self.users.len(),
                forall|j: int| 0 <= j < i ==> !self.users@[j].live || self.users@[j].key != key,
            decreases self.users.len() - i,
        {
            if self.users[i].live && self.users[i].key == key { return Some(i); }
            i += 1;
        }
        None
    }
    fn ip_index(&self, user: u64, key: u128) -> (out: Option<usize>)
        requires self.well_formed(),
        ensures match out {
            Some(i) => i < self.ips.len() && self.ips@[i as int].live
                && self.ips@[i as int].user == user && self.ips@[i as int].key == key,
            None => forall|j: int| 0 <= j < self.ips.len() ==> !self.ips@[j].live
                || self.ips@[j].user != user || self.ips@[j].key != key,
        },
    {
        let mut i = 0;
        while i < self.ips.len()
            invariant i <= self.ips.len(),
                forall|j: int| 0 <= j < i ==> !self.ips@[j].live || self.ips@[j].user != user || self.ips@[j].key != key,
            decreases self.ips.len() - i,
        {
            if self.ips[i].live && self.ips[i].user == user && self.ips[i].key == key { return Some(i); }
            i += 1;
        }
        None
    }
    proof fn preserve_owners(&self, before: &Self)
        requires before.well_formed(),
            self.ips.len() == before.ips.len(), self.users.len() >= before.users.len(),
            forall|j: int| 0 <= j < self.ips.len() && self.ips@[j].live
                ==> before.ips@[j].live && self.ips@[j].user == before.ips@[j].user,
            forall|i: int, j: int| 0 <= i < before.users.len() && 0 <= j < self.ips.len()
                && before.users@[i].live && self.ips@[j].live && before.users@[i].key == self.ips@[j].user
                ==> self.users@[i].live && self.users@[i].key == before.users@[i].key,
        ensures forall|j: int| 0 <= j < self.ips.len() && self.ips@[j].live ==> self.has_user(self.ips@[j].user),
    {
        assert forall|j: int| 0 <= j < self.ips.len() && self.ips@[j].live implies self.has_user(self.ips@[j].user) by {
            let key = self.ips@[j].user;
            assert(before.has_user(key));
            let i = choose|i: int| 0 <= i < before.users.len() && before.users@[i].live && before.users@[i].key == key;
            assert(self.users@[i].live && self.users@[i].key == key);
        }
    }
    fn put_user(&mut self, row: User, cap: usize) -> (ok: bool)
        requires old(self).well_formed(), row.live,
            match row.ticket { None => true, Some(t) => t.user == row.key && 0 < t.serial <= old(self).serial },
        ensures final(self).well_formed(), final(self).ips_spec() == old(self).ips_spec(),
            ok == old(self).room_user(row.key, cap),
            final(self).serial == old(self).serial,
            old(self).users.len() <= final(self).users.len() <= old(self).users.len() + 1,
            ok ==> exists|j: int| 0 <= j < final(self).users.len() && final(self).users@[j] == row,
            old(self).users.len() <= cap ==> final(self).users.len() <= cap,
            !ok ==> *final(self) == *old(self),
            forall|j: int| 0 <= j < old(self).users.len() && old(self).users@[j].live && old(self).users@[j].key != row.key
                ==> final(self).users@[j] == old(self).users@[j],
    {
        if let Some(i) = self.user_index(row.key) {
            self.users.set(i, row);
            assert(self.users@[i as int] == row);
            proof { self.preserve_owners(old(self)); }
            return true;
        }
        let mut i = 0;
        while i < self.users.len()
            invariant *self == *old(self), self.well_formed(), i <= self.users.len(),
                match row.ticket { None => true, Some(t) => t.user == row.key && 0 < t.serial <= self.serial },
                forall|j: int| 0 <= j < self.users.len() ==> !self.users@[j].live || self.users@[j].key != row.key,
                forall|j: int| 0 <= j < i ==> self.users@[j].live,
            decreases self.users.len() - i,
        {
            if !self.users[i].live {
                self.users.set(i, row);
                assert(self.users@[i as int] == row);
                proof { self.preserve_owners(old(self)); }
                return true;
            }
            i += 1;
        }
        if self.users.len() >= cap { return false; }
        let ghost index = self.users.len();
        self.users.push(row);
        assert(self.users@[index as int] == row);
        proof { self.preserve_owners(old(self)); }
        true
    }
    fn put_ip(&mut self, row: Ip, cap: usize) -> (ok: bool)
        requires old(self).well_formed(), row.live, old(self).has_user(row.user),
        ensures final(self).well_formed(), final(self).users_spec() == old(self).users_spec(),
            ok == old(self).room_ip(row.user, row.key, cap),
            final(self).serial == old(self).serial,
            old(self).ips.len() <= final(self).ips.len() <= old(self).ips.len() + 1,
            ok ==> exists|j: int| 0 <= j < final(self).ips.len() && final(self).ips@[j] == row,
            old(self).ips.len() <= cap ==> final(self).ips.len() <= cap,
            !ok ==> *final(self) == *old(self),
            forall|j: int| 0 <= j < old(self).ips.len() && old(self).ips@[j].live
                && (old(self).ips@[j].user != row.user || old(self).ips@[j].key != row.key)
                ==> final(self).ips@[j] == old(self).ips@[j],
    {
        if let Some(i) = self.ip_index(row.user, row.key) {
            self.ips.set(i, row);
            assert(self.ips@[i as int] == row);
            assert forall|j: int| 0 <= j < self.ips.len() && self.ips@[j].live implies self.has_user(self.ips@[j].user) by {
                if j != i { assert(old(self).has_user(self.ips@[j].user)); }
            }
            return true;
        }
        let mut i = 0;
        while i < self.ips.len()
            invariant *self == *old(self), self.well_formed(), self.has_user(row.user), i <= self.ips.len(),
                forall|j: int| 0 <= j < self.ips.len() ==> !self.ips@[j].live || self.ips@[j].user != row.user || self.ips@[j].key != row.key,
                forall|j: int| 0 <= j < i ==> self.ips@[j].live,
            decreases self.ips.len() - i,
        {
            if !self.ips[i].live {
                self.ips.set(i, row);
                assert(self.ips@[i as int] == row);
                assert forall|j: int| 0 <= j < self.ips.len() && self.ips@[j].live implies self.has_user(self.ips@[j].user) by {
                    if j != i { assert(old(self).has_user(self.ips@[j].user)); }
                }
                return true;
            }
            i += 1;
        }
        if self.ips.len() >= cap { return false; }
        let ghost index = self.ips.len();
        self.ips.push(row);
        assert(self.ips@[index as int] == row);
        true
    }

    pub closed spec fn seen_count(&self, user: u64) -> int {
        self.ips@.filter(|p: Ip| p.live && p.user == user && p.seen).len() as int
    }
    fn count_seen(&self, user: u64) -> (count: usize)
        ensures count == self.seen_count(user),
    {
        let mut i = 0;
        let mut count = 0;
        while i < self.ips.len()
            invariant i <= self.ips.len(), count <= i,
                count == self.ips@.subrange(0, i as int).filter(|p: Ip| p.live && p.user == user && p.seen).len(),
            decreases self.ips.len() - i,
        {
            let p = self.ips[i];
            proof { self.ips@.subrange(0, i as int).lemma_filter_push(p, |p: Ip| p.live && p.user == user && p.seen);
                assert(self.ips@.subrange(0, i as int + 1) == self.ips@.subrange(0, i as int).push(p)); }
            if p.live && p.user == user && p.seen { count += 1; }
            i += 1;
        }
        count
    }

    /// Reset seen flags, optionally remove one/all IPs or clear deadlines.
    fn change_ips(&mut self, user: u64, remove: Option<u128>, all: bool, unlock: bool, clear_seen: bool)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).users_spec() == old(self).users_spec(),
            final(self).serial == old(self).serial, final(self).ips.len() == old(self).ips.len(),
            forall|j: int| 0 <= j < final(self).ips.len() ==> final(self).ips@[j] ==
                (if old(self).ips@[j].live && old(self).ips@[j].user == user {
                    let p = old(self).ips@[j];
                    Ip { live: !(all || remove == Some(p.key)),
                        seen: if clear_seen { false } else { p.seen },
                        deadline: if unlock { None } else { p.deadline }, ..p }
                } else { old(self).ips@[j] }),
    {
        let mut i = 0;
        while i < self.ips.len()
            invariant i <= self.ips.len(), self.ips.len() == old(self).ips.len(),
                self.users@ == old(self).users@, self.serial == old(self).serial, self.well_formed(),
                forall|j: int| i <= j < self.ips.len() ==> self.ips@[j] == old(self).ips@[j],
                forall|j: int| 0 <= j < i ==> self.ips@[j] ==
                    (if old(self).ips@[j].live && old(self).ips@[j].user == user {
                        let p = old(self).ips@[j];
                        Ip { live: !(all || remove == Some(p.key)), seen: if clear_seen { false } else { p.seen },
                            deadline: if unlock { None } else { p.deadline }, ..p }
                    } else { old(self).ips@[j] }),
            decreases self.ips.len() - i,
        {
            let p = self.ips[i];
            if p.live && p.user == user {
                let p = if unlock { unlock_ip(p) } else { p };
                self.ips.set(i, Ip { live: !(all || remove == Some(p.key)),
                    seen: if clear_seen { false } else { p.seen }, ..p });
            }
            i += 1;
        }
    }

    /// Count before password verification. A later valid-config attempt invalidates the ticket.
    // Bound the solver budget for the composed table-update postconditions.
    #[verifier::rlimit(30)]
    pub fn attempt(&mut self, c: Config, now: u64, user: u64, ip: u128) -> (out: Decision)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).isolated(old(self), user),
            (out is Allow) == old(self).permits(c, now, user, ip),
            out is Allow ==> final(self).ip_value(user, ip) == old(self).recorded_attempt(c, now, user, ip),
            old(self).crosses_unique(c, now, user, ip) ==> final(self).user_value(user, now).deadline
                == Some(capped(old(self).attempt_time(user, now) as int + c.base_seconds as int)),
            old(self).crosses_unique(c, now, user, ip) ==> forall|j: int| 0 <= j < final(self).ips_spec().len()
                && final(self).ips_spec()[j].live && final(self).ips_spec()[j].user == user ==> !final(self).ips_spec()[j].seen,
            match out { Decision::Allow(t) => final(self).current(t) && final(self).issued(old(self), t, user, ip), _ => true },
            old(self).users_spec().len() <= c.max_users ==> final(self).users_spec().len() <= c.max_users,
            old(self).ips_spec().len() <= c.max_ips ==> final(self).ips_spec().len() <= c.max_ips,
    {
        if !c.is_valid() { return Decision::Deny(Denial::InvalidConfig); }
        let mut u = match self.user_index(user) {
            Some(i) => self.users[i],
            None => User { key: user, live: true, deadline: None, time: now, ticket: None },
        };
        assert(u == self.user_value(user, now));
        let now = effective_time(u.time, now);
        u.time = now;
        u.ticket = None;
        if !self.put_user(u, c.max_users) { return Decision::Deny(Denial::Capacity); }
        if self.serial == u64::MAX { return Decision::Deny(Denial::Exhausted); }
        if is_locked(u.deadline, now) { return Decision::Deny(Denial::UserLocked); }
        let old_ip = self.ip_index(user, ip);
        let mut p = match old_ip {
            Some(i) => self.ips[i],
            None => Ip { user, key: ip, live: true, seen: false, attempts: 0, locks: 0, deadline: None },
        };
        assert(p == old(self).ip_value(user, ip));
        if unique_overflow(p.seen, self.count_seen(user), c.unique_ips) {
            self.change_ips(user, None, false, false, true);
            u.deadline = Some(add(now, c.base_seconds));
            self.put_user(u, c.max_users);
            return Decision::Deny(Denial::UserLocked);
        }
        p.seen = true;
        if !self.put_ip(p, c.max_ips) { return Decision::Deny(Denial::Capacity); }
        if is_locked(p.deadline, now) { return Decision::Deny(Denial::IpLocked); }
        p = record(p, c, now);
        self.put_ip(p, c.max_ips);
        self.serial += 1;
        let ticket = Ticket { user, ip, serial: self.serial };
        u.ticket = Some(ticket);
        self.put_user(u, c.max_users);
        Decision::Allow(ticket)
    }

    /// True authorizes the adapter to admit the matching successful verification.
    pub fn success(&mut self, c: Config, now: u64, ticket: Ticket) -> (ok: bool)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).isolated(old(self), ticket.user_key()),
            ok == (c.valid() && old(self).current(ticket)),
            ok ==> !final(self).current(ticket),
            final(self).ips_spec().len() == old(self).ips_spec().len(),
            ok ==> forall|j: int| 0 <= j < final(self).ips_spec().len() ==> final(self).ips_spec()[j] ==
                (if old(self).ips_spec()[j].live && old(self).ips_spec()[j].user == ticket.user_key() {
                    let p = old(self).ips_spec()[j];
                    Ip { live: p.key != ticket.ip_key(), seen: false, ..p }
                } else { old(self).ips_spec()[j] }),
            ok ==> forall|j: int| 0 <= j < final(self).ips_spec().len()
                && final(self).ips_spec()[j].live && final(self).ips_spec()[j].user == ticket.user_key()
                ==> !final(self).ips_spec()[j].seen && final(self).ips_spec()[j].key != ticket.ip_key(),
            !ok ==> *final(self) == *old(self),
    {
        if !c.is_valid() { return false; }
        let i = match self.user_index(ticket.user) { Some(i) => i, None => return false };
        let u = self.users[i];
        if u.ticket != Some(ticket) { return false; }
        self.change_ips(ticket.user, Some(ticket.ip), false, false, true);
        self.users.set(i, User { time: effective_time(u.time, now), ticket: None, ..u });
        proof { self.preserve_owners(old(self)); }
        true
    }

    pub fn unlock(&mut self, c: Config, now: u64, user: u64)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).isolated(old(self), user),
            final(self).ips_spec().len() == old(self).ips_spec().len(),
            c.valid() ==> forall|j: int| 0 <= j < final(self).ips_spec().len() ==> final(self).ips_spec()[j] ==
                (if old(self).ips_spec()[j].live && old(self).ips_spec()[j].user == user {
                    Ip { deadline: None, ..old(self).ips_spec()[j] }
                } else { old(self).ips_spec()[j] }),
            c.valid() ==> forall|j: int| 0 <= j < final(self).users_spec().len()
                && final(self).users_spec()[j].live && final(self).users_spec()[j].key == user
                ==> final(self).users_spec()[j].deadline == None && final(self).users_spec()[j].ticket == None,
            c.valid() ==> forall|j: int| 0 <= j < final(self).ips_spec().len()
                && final(self).ips_spec()[j].live && final(self).ips_spec()[j].user == user
                ==> final(self).ips_spec()[j].deadline == None,
    {
        if !c.is_valid() { return; }
        if let Some(i) = self.user_index(user) {
            let u = self.users[i];
            self.change_ips(user, None, false, true, false);
            self.users.set(i, User { deadline: None, ticket: None, time: effective_time(u.time, now), ..u });
            proof { self.preserve_owners(old(self)); }
        }
    }
    fn any_ip_locked(&self, user: u64, now: u64) -> (yes: bool)
        ensures yes == exists|j: int| 0 <= j < self.ips.len() && self.ips@[j].live
            && self.ips@[j].user == user && locked(self.ips@[j].deadline, now),
    {
        let mut i = 0;
        while i < self.ips.len()
            invariant i <= self.ips.len(),
                forall|j: int| 0 <= j < i ==> !self.ips@[j].live || self.ips@[j].user != user || !locked(self.ips@[j].deadline, now),
            decreases self.ips.len() - i,
        {
            let p = self.ips[i];
            if p.live && p.user == user && is_locked(p.deadline, now) { return true; }
            i += 1;
        }
        false
    }
    /// Clean one username. The adapter schedules a bounded scan of user keys.
    pub fn cleanup(&mut self, c: Config, now: u64, user: u64) -> (removed: bool)
        requires old(self).well_formed(),
        ensures final(self).well_formed(), final(self).isolated(old(self), user),
            removed == old(self).removable(c, now, user),
            removed ==> forall|j: int| 0 <= j < final(self).users_spec().len()
                && final(self).users_spec()[j].key == user ==> !final(self).users_spec()[j].live,
            removed ==> forall|j: int| 0 <= j < final(self).ips_spec().len()
                && final(self).ips_spec()[j].user == user ==> !final(self).ips_spec()[j].live,
            !removed ==> *final(self) == *old(self),
    {
        if !c.is_valid() { return false; }
        let i = match self.user_index(user) { Some(i) => i, None => return false };
        let u = self.users[i];
        let now = effective_time(u.time, now);
        if now - u.time <= c.retention_seconds || is_locked(u.deadline, now) || self.any_ip_locked(user, now) {
            return false;
        }
        self.change_ips(user, None, true, false, true);
        self.users.set(i, User { live: false, ticket: None, ..u });
        proof { self.preserve_owners(old(self)); }
        true
    }
}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serial_exhaustion_never_reuses_a_ticket() {
        let mut core = Core {
            users: Vec::new(),
            ips: Vec::new(),
            serial: u64::MAX - 1,
        };
        let config = Config {
            max_users: 1,
            max_ips: 1,
            unique_ips: 1,
            attempts: 2,
            base_seconds: 1,
            scale: 1,
            retention_seconds: 1,
        };
        let Decision::Allow(ticket) = core.attempt(config, 0, 0, 0) else {
            panic!("last serial must be usable");
        };
        assert!(core.success(config, 0, ticket));
        assert!(core.cleanup(config, 2, 0));
        assert_eq!(
            core.attempt(config, 2, 0, 0),
            Decision::Deny(Denial::Exhausted)
        );
        assert!(!core.success(config, 2, ticket));
        core.unlock(config, 2, 0);
        assert_eq!(
            core.attempt(config, 2, 0, 0),
            Decision::Deny(Denial::Exhausted)
        );
    }
}
