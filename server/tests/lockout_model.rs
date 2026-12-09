//! Independent map/set and event-history oracle; no production policy helpers.
use clipcascade_rs::lockout::{Config, Core, Decision, Denial, Ticket};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Address {
    since_lock: Vec<u64>,
    lock_events: Vec<u64>,
    until: Option<u64>,
}
#[derive(Default)]
struct Account {
    addresses: BTreeMap<u128, Address>,
    unique: BTreeSet<u128>,
    until: Option<u64>,
    clock: u64,
    pending: Option<(usize, u128)>,
}
#[derive(Default)]
struct Model {
    accounts: BTreeMap<u64, Account>,
}
impl Model {
    fn attempt(
        &mut self,
        c: Config,
        time: u64,
        user: u64,
        ip: u128,
        event: usize,
    ) -> Result<(), Denial> {
        if !self.accounts.contains_key(&user) && self.accounts.len() == c.max_users {
            return Err(Denial::Capacity);
        }
        let total_addresses: usize = self.accounts.values().map(|a| a.addresses.len()).sum();
        let a = self.accounts.entry(user).or_default();
        a.clock = a.clock.max(time);
        a.pending = None;
        if a.until.is_some_and(|end| a.clock <= end) {
            return Err(Denial::UserLocked);
        }
        let mut next_set = a.unique.clone();
        next_set.insert(ip);
        if next_set.len() > c.unique_ips {
            a.unique.clear();
            a.until =
                Some(((a.clock as u128 + c.base_seconds as u128).min(u64::MAX as u128)) as u64);
            return Err(Denial::UserLocked);
        }
        if !a.addresses.contains_key(&ip) && total_addresses == c.max_ips {
            return Err(Denial::Capacity);
        }
        a.unique = next_set;
        let p = a.addresses.entry(ip).or_default();
        if p.until.is_some_and(|end| a.clock <= end) {
            return Err(Denial::IpLocked);
        }
        p.since_lock.push(a.clock);
        if p.since_lock.len() as u64 == c.attempts {
            p.since_lock.clear();
            p.lock_events.push(a.clock);
            let delay = (c.base_seconds as u128 * c.scale as u128)
                .saturating_mul(p.lock_events.len() as u128)
                .min(u64::MAX as u128);
            p.until = Some((a.clock as u128 + delay).min(u64::MAX as u128) as u64);
        }
        a.pending = Some((event, ip));
        Ok(())
    }
    fn success(&mut self, now: u64, user: u64, ip: u128, event: usize) -> bool {
        let Some(a) = self.accounts.get_mut(&user) else {
            return false;
        };
        if a.pending != Some((event, ip)) {
            return false;
        }
        a.addresses.remove(&ip);
        a.unique.clear();
        a.pending = None;
        a.clock = a.clock.max(now);
        true
    }
    fn unlock(&mut self, now: u64, user: u64) {
        if let Some(a) = self.accounts.get_mut(&user) {
            a.until = None;
            a.pending = None;
            a.clock = a.clock.max(now);
            for ip in a.addresses.values_mut() {
                ip.until = None;
            }
        }
    }
    fn cleanup(&mut self, c: Config, now: u64, user: u64) -> bool {
        let Some(a) = self.accounts.get(&user) else {
            return false;
        };
        let expired = now as u128 > a.clock as u128 + c.retention_seconds as u128
            && a.until.is_none_or(|end| end < now)
            && a.addresses
                .values()
                .all(|p| p.until.is_none_or(|end| end < now));
        if expired {
            self.accounts.remove(&user);
        }
        expired
    }
    fn check(&self, s: &Core, c: Config) {
        assert!(s.users().len() <= c.max_users && s.ips().len() <= c.max_ips);
        let live_users: BTreeMap<_, _> = s
            .users()
            .iter()
            .filter(|u| u.live)
            .map(|u| (u.key, u))
            .collect();
        assert_eq!(live_users.len(), self.accounts.len());
        assert_eq!(
            s.users().iter().filter(|u| u.live).count(),
            live_users.len()
        );
        let mut ips = BTreeSet::new();
        for p in s.ips().iter().filter(|p| p.live) {
            assert!(ips.insert((p.user, p.key)));
        }
        let expected_ips: BTreeSet<_> = self
            .accounts
            .iter()
            .flat_map(|(user, a)| a.addresses.keys().map(|ip| (*user, *ip)))
            .collect();
        assert_eq!(ips, expected_ips);
        for (key, a) in &self.accounts {
            let u = live_users[key];
            assert_eq!(
                (u.deadline, u.time, u.ticket.is_some()),
                (a.until, a.clock, a.pending.is_some())
            );
            let seen: BTreeSet<_> = s
                .ips()
                .iter()
                .filter(|p| p.live && p.user == *key && p.seen)
                .map(|p| p.key)
                .collect();
            assert_eq!(seen, a.unique);
            for (ip, p) in &a.addresses {
                let real = s
                    .ips()
                    .iter()
                    .find(|r| r.live && r.user == *key && r.key == *ip)
                    .unwrap();
                assert_eq!(
                    (real.attempts, real.locks, real.deadline),
                    (
                        p.since_lock.len() as u64,
                        p.lock_events.len() as u64,
                        p.until
                    )
                );
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn stateful_map_and_event_history_model(
        max_users in 1usize..5, max_ips in 1usize..10, unique_ips in 1usize..5,
        attempts in 1u64..5, base_seconds in 1u64..20, scale in 1u64..4,
        retention_seconds in 1u64..30,
        actions in prop::collection::vec((0u8..6, 0u64..6, 0u128..6,
            prop_oneof![12 => 0u64..250, 1 => Just(u64::MAX), 1 => Just(u64::MAX - 1)], 0usize..250), 1..250)
    ) {
        let c = Config { max_users, max_ips, unique_ips, attempts, base_seconds, scale, retention_seconds };
        let mut s = Core::new(); let mut model = Model::default();
        let mut tickets: Vec<(Ticket, u64, u128, usize)> = Vec::new();
        for (event, (action, user, ip, now, saved)) in actions.into_iter().enumerate() {
            match action {
                0..=2 => {
                    let expected = model.attempt(c, now, user, ip, event);
                    match (s.attempt(c, now, user, ip), expected) {
                        (Decision::Allow(t), Ok(())) => tickets.push((t, user, ip, event)),
                        (Decision::Deny(actual), Err(expected)) => prop_assert_eq!(actual, expected),
                        (actual, expected) => prop_assert!(false, "decision mismatch: {actual:?} {expected:?}"),
                    }
                }
                3 => if !tickets.is_empty() {
                    let (ticket, user, ip, event) = tickets[saved % tickets.len()];
                    prop_assert_eq!(s.success(c, now, ticket), model.success(now, user, ip, event));
                },
                4 => { s.unlock(c, now, user); model.unlock(now, user); }
                _ => prop_assert_eq!(s.cleanup(c, now, user), model.cleanup(c, now, user)),
            }
            model.check(&s, c);
        }
    }
}
