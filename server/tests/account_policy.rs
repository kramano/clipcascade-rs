use clipcascade_rs::account_policy::{can_create, should_purge};
use proptest::prelude::*;

#[test]
fn exact_cutoff_and_unknown_age() {
    for signup in [None, Some(-1), Some(0), Some(99), Some(100), Some(101)] {
        for login in [None, Some(-1), Some(0), Some(99), Some(100), Some(101)] {
            assert!(!should_purge(true, signup, login, i64::MAX));
            let expected = login.filter(|t| *t > 0).or(signup.filter(|t| *t > 0));
            assert_eq!(
                should_purge(false, signup, login, 100),
                expected.is_some_and(|t| t < 100)
            );
        }
    }
    assert!(!can_create(false, 0, Some(0)));
    assert!(can_create(true, u64::MAX, Some(0)));
    assert!(can_create(false, u64::MAX, None));
    assert!(!can_create(false, u64::MAX, Some(u64::MAX)));
}

proptest! {
    #[test]
    fn policy_matches_independent_boundary_model(signup in proptest::option::of(any::<i64>()), login in proptest::option::of(any::<i64>()), cutoff in any::<i64>(), admin in any::<bool>(), count in any::<u64>(), cap in proptest::option::of(any::<u64>())) {
        let activity = login.filter(|t| *t > 0).or(signup.filter(|t| *t > 0));
        let age = activity.map(|t| cutoff as i128 - t as i128);
        prop_assert_eq!(should_purge(admin, signup, login, cutoff), !admin && age.is_some_and(|age| age > 0));
        prop_assert_eq!(can_create(admin, count, cap), admin || cap.is_none_or(|maximum| maximum as i128 - count as i128 > 0));
    }
}
