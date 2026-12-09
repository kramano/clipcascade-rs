use clipcascade_rs::lockout::*;

fn config() -> Config {
    Config {
        max_users: 3,
        max_ips: 8,
        unique_ips: 2,
        attempts: 2,
        base_seconds: 10,
        scale: 2,
        retention_seconds: 50,
    }
}
fn allow(core: &mut Core, c: Config, t: u64, u: u64, ip: u128) -> Ticket {
    match core.attempt(c, t, u, ip) {
        Decision::Allow(t) => t,
        other => panic!("{other:?}"),
    }
}
fn ip(core: &Core, user: u64, key: u128) -> Ip {
    *core
        .ips()
        .iter()
        .find(|p| p.live && p.user == user && p.key == key)
        .unwrap()
}

#[test]
fn threshold_attempt_is_allowed_and_deadline_is_inclusive() {
    let (mut s, c) = (Core::new(), config());
    allow(&mut s, c, 0, 1, 1);
    allow(&mut s, c, 0, 1, 1);
    assert_eq!(ip(&s, 1, 1).deadline, Some(20));
    for now in [0, 19, 20] {
        assert_eq!(s.attempt(c, now, 1, 1), Decision::Deny(Denial::IpLocked));
    }
    allow(&mut s, c, 21, 1, 1);
    allow(&mut s, c, 21, 1, 1);
    assert_eq!(ip(&s, 1, 1).deadline, Some(61));
}
#[test]
fn unique_ip_overflow_denies_trigger_and_clears_only_seen_set() {
    let (mut s, c) = (Core::new(), config());
    allow(&mut s, c, 5, 1, 10);
    allow(&mut s, c, 5, 1, 11);
    assert_eq!(s.attempt(c, 5, 1, 12), Decision::Deny(Denial::UserLocked));
    assert!(s.ips().iter().all(|p| !p.seen));
    assert_eq!(s.ips().len(), 2);
    assert_eq!(s.attempt(c, 15, 1, 10), Decision::Deny(Denial::UserLocked));
    allow(&mut s, c, 16, 1, 10);
    assert_eq!(ip(&s, 1, 10).locks, 1);
}
#[test]
fn success_resets_one_ip_and_seen_membership_without_resetting_other_penalties() {
    let (mut s, c) = (Core::new(), config());
    allow(&mut s, c, 1, 1, 10);
    allow(&mut s, c, 1, 1, 10);
    let t = allow(&mut s, c, 1, 1, 11);
    assert!(s.success(c, 1, t));
    assert_eq!(ip(&s, 1, 10).locks, 1);
    assert_eq!(ip(&s, 1, 10).deadline, Some(21));
    assert!(!ip(&s, 1, 10).seen);
    assert!(!s.ips().iter().any(|p| p.live && p.key == 11));
    assert!(!s.success(c, 1, t));
}
#[test]
fn stale_success_cannot_erase_newer_attempt_unlock_or_recreated_user() {
    let (mut s, c) = (Core::new(), config());
    let old = allow(&mut s, c, 1, 1, 10);
    let newer = allow(&mut s, c, 1, 1, 10);
    assert!(!s.success(c, 1, old));
    assert_eq!(ip(&s, 1, 10).deadline, Some(21));
    s.unlock(c, 2, 1);
    assert!(!s.success(c, 2, newer));
    assert_eq!(ip(&s, 1, 10).locks, 1);
    assert_eq!(ip(&s, 1, 10).deadline, None);
    let before_cleanup = allow(&mut s, c, 3, 1, 10);
    assert!(s.cleanup(c, 54, 1));
    let after_cleanup = allow(&mut s, c, 54, 1, 10);
    assert!(!s.success(c, 54, before_cleanup));
    assert!(s.success(c, 54, after_cleanup));
}
#[test]
fn denied_attempt_invalidates_pending_success_but_foreign_user_does_not() {
    let (mut s, c) = (Core::new(), config());
    allow(&mut s, c, 1, 1, 10);
    let t = allow(&mut s, c, 1, 1, 10);
    allow(&mut s, c, 1, 2, 10);
    assert!(s.success(c, 1, t));
    allow(&mut s, c, 1, 1, 10);
    let t = allow(&mut s, c, 1, 1, 10);
    assert_eq!(s.attempt(c, 1, 1, 10), Decision::Deny(Denial::IpLocked));
    assert!(!s.success(c, 1, t));
}
#[test]
fn cleanup_and_capacity_never_evict_active_locks() {
    let mut c = config();
    c.max_users = 1;
    c.max_ips = 1;
    c.retention_seconds = 1;
    let mut s = Core::new();
    allow(&mut s, c, 1, 1, 10);
    allow(&mut s, c, 1, 1, 10);
    assert_eq!(s.attempt(c, 2, 2, 10), Decision::Deny(Denial::Capacity));
    assert_eq!(s.attempt(c, 2, 1, 11), Decision::Deny(Denial::Capacity));
    assert!(!s.cleanup(c, 21, 1));
    assert!(s.cleanup(c, 22, 1));
    allow(&mut s, c, 22, 2, 11);
    assert_eq!(s.users().len(), 1);
    assert_eq!(s.ips().len(), 1);
}
#[test]
fn backward_time_and_maximum_values_have_defined_behavior() {
    let mut c = config();
    c.attempts = 1;
    c.base_seconds = u64::MAX;
    c.scale = u64::MAX;
    let mut s = Core::new();
    allow(&mut s, c, 100, 1, u128::MAX);
    assert_eq!(ip(&s, 1, u128::MAX).deadline, Some(u64::MAX));
    assert_eq!(
        s.attempt(c, 0, 1, u128::MAX),
        Decision::Deny(Denial::IpLocked)
    );
    assert!(!s.cleanup(c, u64::MAX, 1));
    s.unlock(c, u64::MAX, 1);
    allow(&mut s, c, 0, 1, u128::MAX);
    assert_eq!(ip(&s, 1, u128::MAX).deadline, Some(u64::MAX));
    let p = Ip {
        user: 9,
        key: 5,
        live: true,
        seen: true,
        attempts: u64::MAX,
        locks: u64::MAX,
        deadline: None,
    };
    let p = record(p, c, u64::MAX);
    assert_eq!(
        (p.attempts, p.locks, p.deadline),
        (0, u64::MAX, Some(u64::MAX))
    );
    assert_eq!(multiply(u64::MAX, u64::MAX), u64::MAX);
    assert_eq!(multiply(u64::MAX, 0), 0);
    assert_eq!(add(u64::MAX, 1), u64::MAX);
}
#[test]
fn invalid_configuration_is_a_noop() {
    let mut s = Core::new();
    let c = config();
    let t = allow(&mut s, c, 0, 1, 1);
    let before = format!("{s:?}");
    for field in 0..7 {
        let mut invalid = c;
        match field {
            0 => invalid.max_users = 0,
            1 => invalid.max_ips = 0,
            2 => invalid.unique_ips = 0,
            3 => invalid.attempts = 0,
            4 => invalid.base_seconds = 0,
            5 => invalid.scale = 0,
            _ => invalid.retention_seconds = 0,
        }
        assert_eq!(
            s.attempt(invalid, 99, 1, 1),
            Decision::Deny(Denial::InvalidConfig)
        );
        assert!(!s.success(invalid, 99, t));
        s.unlock(invalid, 99, 1);
        assert!(!s.cleanup(invalid, 99, 1));
        assert_eq!(format!("{s:?}"), before);
    }
    assert!(s.success(c, 0, t));
}

#[test]
fn user_lock_and_idle_boundary_survive_cleanup() {
    let c = Config {
        unique_ips: 1,
        attempts: 100,
        retention_seconds: 1,
        ..config()
    };
    let mut s = Core::new();
    allow(&mut s, c, 1, 1, 1);
    assert_eq!(s.attempt(c, 1, 1, 2), Decision::Deny(Denial::UserLocked));
    for now in [0, 2, 3, 11] {
        assert!(!s.cleanup(c, now, 1));
    }
    assert!(s.cleanup(c, 12, 1));
    allow(&mut s, c, 12, 1, 1);
    assert!(!s.cleanup(c, 13, 1));
    assert!(s.cleanup(c, 14, 1));
}

#[test]
fn unlock_preserves_distinct_ips_and_partial_attempt_count() {
    let (mut s, c) = (Core::new(), config());
    allow(&mut s, c, 1, 1, 1);
    allow(&mut s, c, 1, 1, 2);
    s.unlock(c, 1, 1);
    assert_eq!(s.attempt(c, 1, 1, 3), Decision::Deny(Denial::UserLocked));
    s.unlock(c, 1, 1);
    allow(&mut s, c, 1, 1, 1);
    assert_eq!(ip(&s, 1, 1).deadline, Some(21));
    assert_eq!(ip(&s, 1, 1).attempts, 0);
}
