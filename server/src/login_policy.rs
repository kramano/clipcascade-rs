//! Bounded process-local identity adapter for the verified login policy.
use std::{collections::HashMap, net::IpAddr};

use axum::http::HeaderMap;
use clipcascade_rs::lockout::{Config, Core, Decision, Ticket};
use tokio::time::Instant;

pub const MAX_USERNAME_BYTES: usize = 1024;
pub const CLEANUP_BUDGET: usize = 64;

pub fn defaults() -> Config {
    Config {
        max_users: 4096,
        max_ips: 16384,
        unique_ips: 15,
        attempts: 30,
        base_seconds: 60,
        scale: 2,
        retention_seconds: 86400,
    }
}

pub fn valid_config(config: Config) -> bool {
    config.is_valid() && config.max_users <= 65536 && config.max_ips <= 262144
}

/// IPv4 and IPv4-mapped IPv6 identify the same endpoint. All other IPv6
/// addresses retain their exact 128 bits (including IPv4-compatible IPv6).
pub fn ip_key(ip: IpAddr) -> u128 {
    match ip {
        IpAddr::V4(ip) => u128::from(ip.to_ipv6_mapped()),
        IpAddr::V6(ip) => u128::from(ip),
    }
}

#[derive(Clone, Default)]
pub struct TrustedProxies(Vec<u128>);

impl TrustedProxies {
    pub fn parse(value: &str) -> Result<Self, String> {
        if value.is_empty() {
            return Ok(Self::default());
        }
        let mut addresses = Vec::new();
        for part in value.split(',') {
            let ip: IpAddr = part.trim().parse().map_err(
                |_| "CLIPCASCADE_TRUSTED_PROXIES must contain comma-separated IP literals",
            )?;
            if addresses.len() == 64 {
                return Err("CLIPCASCADE_TRUSTED_PROXIES allows at most 64 addresses".into());
            }
            addresses.push(ip_key(ip));
        }
        Ok(Self(addresses))
    }

    /// Only X-Forwarded-For is supported. Reject malformed trusted-proxy
    /// metadata rather than permitting an alternate fallback lockout key.
    pub fn resolve(&self, peer: IpAddr, headers: &HeaderMap) -> Option<IpAddr> {
        if !self.0.contains(&ip_key(peer)) {
            return Some(peer);
        }
        let mut values = headers.get_all("x-forwarded-for").iter();
        let Some(value) = values.next() else {
            return Some(peer);
        };
        if values.next().is_some() || value.as_bytes().len() > 2048 {
            return None;
        }
        let Ok(value) = value.to_str() else {
            return None;
        };
        let mut chain = Vec::new();
        for part in value.split(',') {
            let Ok(ip) = part.trim().parse::<IpAddr>() else {
                return None;
            };
            if chain.len() == 32 {
                return None;
            }
            chain.push(ip);
        }
        let mut current = peer;
        for ip in chain.into_iter().rev() {
            if !self.0.contains(&ip_key(current)) {
                break;
            }
            current = ip;
        }
        Some(current)
    }
}

/// Snapshot after the accepted attempt, before successful admission clears it.
#[derive(Clone)]
pub struct LoginActivity {
    pub ip: IpAddr,
    pub failures: i64,
    pub lockout_seconds: i64,
}

pub struct Policy {
    core: Core,
    config: Config,
    names: HashMap<String, u64>,
    slots: Vec<Option<String>>,
    cursor: usize,
    started: Instant,
    #[cfg(test)]
    time: Option<u64>,
}

impl Policy {
    pub fn new(config: Config) -> Self {
        Self {
            core: Core::new(),
            config,
            names: HashMap::new(),
            slots: Vec::new(),
            cursor: 0,
            started: Instant::now(),
            #[cfg(test)]
            time: None,
        }
    }

    fn now(&self) -> u64 {
        #[cfg(test)]
        if let Some(now) = self.time {
            return now;
        }
        self.started.elapsed().as_secs()
    }

    #[cfg(test)]
    pub fn set_time(&mut self, now: u64) {
        self.time = Some(now);
    }

    pub fn attempt(&mut self, username: &str, ip: IpAddr) -> Option<Ticket> {
        let key = if let Some(key) = self.names.get(username) {
            *key
        } else {
            if username.len() > MAX_USERNAME_BYTES || self.names.len() >= self.config.max_users {
                return None;
            }
            let slot = self
                .slots
                .iter()
                .position(Option::is_none)
                .unwrap_or(self.slots.len());
            if slot == self.slots.len() {
                self.slots.push(None);
            }
            self.slots[slot] = Some(username.to_owned());
            self.names.insert(username.to_owned(), slot as u64);
            slot as u64
        };
        match self.core.attempt(self.config, self.now(), key, ip_key(ip)) {
            Decision::Allow(ticket) => Some(ticket),
            Decision::Deny(_) => None,
        }
    }

    pub fn login_activity(&self, username: &str, ip: IpAddr) -> LoginActivity {
        let entry = self.names.get(username).and_then(|user| {
            self.core
                .ips()
                .iter()
                .find(|entry| entry.live && entry.user == *user && entry.key == ip_key(ip))
        });
        let (failures, lockout_seconds) = entry.map_or((0, 0), |entry| {
            let attempts = entry
                .locks
                .saturating_mul(self.config.attempts)
                .saturating_add(entry.attempts);
            let completed_locks = entry.locks.saturating_sub(u64::from(entry.attempts == 0));
            (
                attempts.saturating_sub(1),
                self.config
                    .base_seconds
                    .saturating_mul(self.config.scale)
                    .saturating_mul(completed_locks),
            )
        });
        LoginActivity {
            ip,
            failures: failures.min(i64::MAX as u64) as i64,
            lockout_seconds: lockout_seconds.min(i64::MAX as u64) as i64,
        }
    }

    pub fn success(&mut self, ticket: Ticket) -> bool {
        self.core.success(self.config, self.now(), ticket)
    }

    pub fn unlock(&mut self, username: &str) -> bool {
        let Some(key) = self.names.get(username).copied() else {
            return false;
        };
        self.core.unlock(self.config, self.now(), key);
        true
    }

    /// Visit at most `budget` slots, including holes. A successful core cleanup
    /// invalidates callbacks before either copy of the username is reclaimed.
    pub fn cleanup(&mut self, budget: usize) {
        for _ in 0..budget.min(self.slots.len()) {
            self.cursor %= self.slots.len();
            let slot = self.cursor;
            self.cursor += 1;
            if self.slots[slot].is_some()
                && self.core.cleanup(self.config, self.now(), slot as u64)
                && let Some(name) = self.slots[slot].take()
            {
                self.names.remove(&name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_proxy_parser_and_chain_fail_closed() {
        for input in [
            "*",
            "127.0.0.1/8",
            "localhost",
            "127.0.0.1,",
            ",",
            "127.0.0.1:80",
        ] {
            assert!(TrustedProxies::parse(input).is_err());
        }
        assert!(TrustedProxies::parse(&["127.0.0.1"; 65].join(",")).is_err());
        let proxies = TrustedProxies::parse("127.0.0.1, ::1").unwrap();
        let peer = "127.0.0.1".parse().unwrap();
        let mut headers = HeaderMap::new();
        for invalid in [
            "",
            "unknown",
            "bad, 192.0.2.1",
            "192.0.2.1,",
            "192.0.2.1:80",
            "[2001:db8::1]",
        ] {
            headers.insert("x-forwarded-for", invalid.parse().unwrap());
            assert_eq!(proxies.resolve(peer, &headers), None);
        }
        headers.insert("x-forwarded-for", "192.0.2.1".parse().unwrap());
        headers.append("x-forwarded-for", "192.0.2.2".parse().unwrap());
        assert_eq!(proxies.resolve(peer, &headers), None);
        headers.clear();
        headers.insert(
            "x-forwarded-for",
            ["192.0.2.1"; 33].join(",").parse().unwrap(),
        );
        assert_eq!(proxies.resolve(peer, &headers), None);
        headers.insert("x-forwarded-for", "192.0.2.1, ::1".parse().unwrap());
        assert_eq!(
            proxies.resolve(peer, &headers),
            Some("192.0.2.1".parse::<IpAddr>().unwrap())
        );
        assert_eq!(
            ip_key("192.0.2.1".parse().unwrap()),
            ip_key("::ffff:c000:201".parse().unwrap())
        );
        assert_ne!(
            ip_key("192.0.2.1".parse().unwrap()),
            ip_key("::c000:201".parse().unwrap())
        );
        assert_eq!(
            ip_key("2001:db8:0:0::1".parse().unwrap()),
            ip_key("2001:db8::1".parse().unwrap())
        );
    }

    #[test]
    fn cleanup_budget_bounds_visits_and_slot_reuse_keeps_old_tickets_inert() {
        let mut c = defaults();
        c.max_users = 3;
        c.retention_seconds = 1;
        let mut policy = Policy::new(c);
        let ip = "127.0.0.1".parse().unwrap();
        policy.set_time(0);
        let old = policy.attempt("alice", ip).unwrap();
        policy.attempt("bob", ip).unwrap();
        policy.attempt("eve", ip).unwrap();
        assert!(policy.attempt("overflow", ip).is_none());
        policy.set_time(2);
        policy.cleanup(1);
        assert_eq!(policy.names.len(), 2);
        assert!(policy.attempt("replacement", ip).is_some());
        assert!(!policy.success(old));
        assert_eq!(policy.slots.len(), 3);
        policy.set_time(4);
        policy.cleanup(3);
        assert!(
            policy
                .attempt(&"x".repeat(MAX_USERNAME_BYTES + 1), ip)
                .is_none()
        );
        assert!(
            policy
                .attempt(&"x".repeat(MAX_USERNAME_BYTES), ip)
                .is_some()
        );
    }
}
