//! Tests of the real Rust body. Expected recipients come from explicit examples
//! or construction labels, never from the implementation's `eligible` predicate.
use clipcascade_server::recipients::{ConnectionSnapshot, LegacyPublish, select_legacy_recipients};
use proptest::prelude::*;
use std::collections::HashSet;

fn publish() -> LegacyPublish {
    LegacyPublish {
        user_id: 7,
        sender_id: 10,
        sender_login_valid: true,
        no_self_echo: false,
        content_size: Some(4),
    }
}

fn connected(id: u64) -> ConnectionSnapshot {
    ConnectionSnapshot {
        id,
        user_id: 7,
        login_valid: true,
        subscribed: true,
        receive_limit: None,
    }
}

#[test]
fn empty_snapshot_has_no_recipients() {
    assert!(select_legacy_recipients(&publish(), &vec![]).is_empty());
}

#[test]
fn several_connections_for_one_user_preserve_snapshot_order() {
    let connections = vec![connected(42), connected(10), connected(11)];
    assert_eq!(
        select_legacy_recipients(&publish(), &connections),
        [42, 10, 11]
    );
}

#[test]
fn foreign_revoked_and_unsubscribed_connections_are_excluded() {
    let connections = vec![
        ConnectionSnapshot {
            user_id: 8,
            ..connected(20)
        },
        ConnectionSnapshot {
            login_valid: false,
            ..connected(21)
        },
        ConnectionSnapshot {
            subscribed: false,
            ..connected(22)
        },
        connected(23),
        // An ID matching the sender does not bypass ownership checks.
        ConnectionSnapshot {
            user_id: 8,
            ..connected(10)
        },
    ];
    assert_eq!(select_legacy_recipients(&publish(), &connections), [23]);
    assert!(select_legacy_recipients(&publish(), &connections[..3].to_vec()).is_empty());
}

#[test]
fn invalid_sender_login_rejects_the_entire_publish() {
    let message = LegacyPublish {
        sender_login_valid: false,
        ..publish()
    };
    assert!(select_legacy_recipients(&message, &vec![connected(10), connected(11)]).is_empty());
}

#[test]
fn echo_opt_out_only_removes_the_sender_and_absent_sender_is_not_invented() {
    let connections = vec![connected(11), connected(10), connected(12)];
    let no_echo = LegacyPublish {
        no_self_echo: true,
        ..publish()
    };
    assert_eq!(
        select_legacy_recipients(&publish(), &connections),
        [11, 10, 12]
    );
    assert_eq!(select_legacy_recipients(&no_echo, &connections), [11, 12]);
    assert_eq!(
        select_legacy_recipients(&publish(), &vec![connected(11)]),
        [11]
    );
}

#[test]
fn limit_is_inclusive_and_legacy_sender_echo_is_exempt() {
    // Matches the independently asserted Java black-box example: size four,
    // sender limit one, other receiver limits three and four.
    let connections = vec![
        ConnectionSnapshot {
            receive_limit: Some(1),
            ..connected(10)
        },
        ConnectionSnapshot {
            receive_limit: Some(3),
            ..connected(11)
        },
        ConnectionSnapshot {
            receive_limit: Some(4),
            ..connected(12)
        },
        ConnectionSnapshot {
            receive_limit: Some(5),
            ..connected(13)
        },
    ];
    assert_eq!(
        select_legacy_recipients(&publish(), &connections),
        [10, 12, 13]
    );
    let no_echo = LegacyPublish {
        no_self_echo: true,
        ..publish()
    };
    assert_eq!(select_legacy_recipients(&no_echo, &connections), [12, 13]);
}

#[test]
fn sender_limit_exemption_does_not_bypass_login_or_subscription() {
    for sender in [
        ConnectionSnapshot {
            login_valid: false,
            receive_limit: Some(0),
            ..connected(10)
        },
        ConnectionSnapshot {
            subscribed: false,
            receive_limit: Some(0),
            ..connected(10)
        },
    ] {
        assert_eq!(
            select_legacy_recipients(&publish(), &vec![sender, connected(11)]),
            [11]
        );
    }
}

#[test]
fn unknown_size_and_absent_limit_do_not_filter() {
    let unknown = LegacyPublish {
        content_size: None,
        ..publish()
    };
    let connections = vec![
        ConnectionSnapshot {
            receive_limit: Some(0),
            ..connected(11)
        },
        ConnectionSnapshot {
            receive_limit: Some(3),
            ..connected(12)
        },
        connected(13),
    ];
    assert_eq!(
        select_legacy_recipients(&unknown, &connections),
        [11, 12, 13]
    );
    assert_eq!(select_legacy_recipients(&publish(), &connections), [13]);
}

#[test]
fn zero_wire_maximum_and_machine_maximum_have_exact_boundaries() {
    let zero_limit = vec![ConnectionSnapshot {
        receive_limit: Some(0),
        ..connected(11)
    }];
    let zero = LegacyPublish {
        content_size: Some(0),
        ..publish()
    };
    let one = LegacyPublish {
        content_size: Some(1),
        ..publish()
    };
    assert_eq!(select_legacy_recipients(&zero, &zero_limit), [11]);
    assert!(select_legacy_recipients(&one, &zero_limit).is_empty());

    // The wire adapter accepts at most 2^53-1. The kernel has no artificial
    // arithmetic bound and additionally handles the full u64 representation.
    for size in [(1_u64 << 53) - 1, u64::MAX] {
        let message = LegacyPublish {
            content_size: Some(size),
            ..publish()
        };
        let connections = vec![
            ConnectionSnapshot {
                receive_limit: Some(size - 1),
                ..connected(11)
            },
            ConnectionSnapshot {
                receive_limit: Some(size),
                ..connected(12)
            },
            ConnectionSnapshot {
                receive_limit: Some(0),
                ..connected(10)
            },
            connected(13),
        ];
        assert_eq!(
            select_legacy_recipients(&message, &connections),
            [12, 10, 13]
        );
    }
}

#[derive(Clone, Copy, Debug)]
enum RecipientCase {
    Unlimited,
    AtLimit,
    ForeignUser,
    RevokedLogin,
    NoSubscription,
    OverLimit,
}

fn recipient_case() -> impl Strategy<Value = RecipientCase> {
    prop_oneof![
        Just(RecipientCase::Unlimited),
        Just(RecipientCase::AtLimit),
        Just(RecipientCase::ForeignUser),
        Just(RecipientCase::RevokedLogin),
        Just(RecipientCase::NoSubscription),
        Just(RecipientCase::OverLimit),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn constructed_recipient_classes_have_exact_membership(
        user in any::<u64>(),
        size in 1_u64..=u64::MAX,
        cases in prop::collection::vec(recipient_case(), 0..256),
    ) {
        let message = LegacyPublish {
            user_id: user,
            sender_id: 0, // None of the generated connections is the sender.
            content_size: Some(size),
            ..publish()
        };
        let mut connections = Vec::new();
        let mut expected = Vec::new();
        for (index, case) in cases.into_iter().enumerate() {
            let id = index as u64 + 1;
            let mut c = ConnectionSnapshot { user_id: user, ..connected(id) };
            // The construction label chooses the expectation before the
            // concrete fields are made. No policy predicate is used as oracle.
            match case {
                RecipientCase::Unlimited => expected.push(id),
                RecipientCase::AtLimit => {
                    expected.push(id);
                    c.receive_limit = Some(size);
                }
                RecipientCase::ForeignUser => c.user_id = user ^ 1,
                RecipientCase::RevokedLogin => c.login_valid = false,
                RecipientCase::NoSubscription => c.subscribed = false,
                RecipientCase::OverLimit => c.receive_limit = Some(size - 1),
            }
            connections.push(c);
        }
        let result = select_legacy_recipients(&message, &connections);
        prop_assert_eq!(&result, &expected);
        prop_assert_eq!(result.iter().collect::<HashSet<_>>().len(), result.len());

        // Reordering a snapshot preserves membership and follows that order.
        connections.reverse();
        expected.reverse();
        prop_assert_eq!(select_legacy_recipients(&message, &connections), expected);
    }

    #[test]
    fn sender_echo_depends_on_opt_out_not_receive_limit(
        size in prop::option::of(any::<u64>()),
        limit in prop::option::of(any::<u64>()),
        no_echo in any::<bool>(),
    ) {
        let message = LegacyPublish { content_size: size, no_self_echo: no_echo, ..publish() };
        let connections = vec![
            ConnectionSnapshot { receive_limit: limit, ..connected(10) },
            connected(11),
        ];
        let expected = if no_echo { vec![11] } else { vec![10, 11] };
        prop_assert_eq!(select_legacy_recipients(&message, &connections), expected);
    }

    #[test]
    fn unknown_size_accepts_every_otherwise_ready_connection(
        limits in prop::collection::vec(prop::option::of(any::<u64>()), 0..256),
    ) {
        let message = LegacyPublish { sender_id: 0, content_size: None, ..publish() };
        let expected: Vec<_> = (1..=limits.len() as u64).collect();
        let connections = limits.into_iter().enumerate().map(|(index, limit)| {
            ConnectionSnapshot { receive_limit: limit, ..connected(index as u64 + 1) }
        }).collect();
        prop_assert_eq!(select_legacy_recipients(&message, &connections), expected);
    }

    #[test]
    fn revoked_sender_cannot_publish_to_any_snapshot(
        size in prop::option::of(any::<u64>()),
        no_echo in any::<bool>(),
        entries in prop::collection::vec(
            (any::<u64>(), any::<bool>(), any::<bool>(), prop::option::of(any::<u64>())),
            0..256,
        ),
    ) {
        let message = LegacyPublish {
            sender_login_valid: false,
            no_self_echo: no_echo,
            content_size: size,
            ..publish()
        };
        let connections = entries.into_iter().enumerate().map(|(index, (user, valid, ready, limit))| {
            ConnectionSnapshot {
                user_id: user,
                login_valid: valid,
                subscribed: ready,
                receive_limit: limit,
                ..connected(index as u64)
            }
        }).collect();
        prop_assert!(select_legacy_recipients(&message, &connections).is_empty());
    }
}
