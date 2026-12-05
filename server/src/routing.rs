//! Extended P2S routing policy. The executable selectors and their independent
//! declarative contracts are shared by the server and Verus.
use crate::state::{ConnectionKey, LoginId, UserId};
use vstd::prelude::*;

verus! {

#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub enum DeliveryKind { LegacyJson, TargetedJson, Ccb1 }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Structural)]
pub struct Capabilities {
    pub binary: bool,
    pub recipient_updates: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Recipient {
    pub key: ConnectionKey,
    pub login: LoginId,
    pub binary: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Snapshot {
    pub recipient: Recipient,
    pub user: UserId,
    pub live: bool,
    pub ready: bool,
    pub updates: bool,
    pub receive_limit: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Structural)]
pub struct Policy {
    pub sender: ConnectionKey,
    pub user: UserId,
    pub sender_live: bool,
    pub sender_binary: bool,
    pub no_self_echo: bool,
    pub content_size: Option<u64>,
    pub kind: DeliveryKind,
}

/// Authorization/readiness and message-kind policy; a target name alone grants
/// no authority. Request membership is an additional, separate condition below.
pub open spec fn eligible(p: Policy, c: Snapshot) -> bool {
    &&& p.sender_live && c.live && c.ready && c.user == p.user
    &&& match p.kind {
        DeliveryKind::LegacyJson => false,
        DeliveryKind::TargetedJson => p.sender_binary
            && (c.recipient.key != p.sender || !p.no_self_echo),
        DeliveryKind::Ccb1 => p.sender_binary && c.recipient.binary
            && c.recipient.key != p.sender && p.content_size.is_some(),
    }
    &&& (p.kind == DeliveryKind::TargetedJson && c.recipient.key == p.sender
        || match (p.content_size, c.receive_limit) {
            (Some(size), Some(limit)) => size <= limit,
            _ => true,
        })
}

pub open spec fn requested(targets: Seq<ConnectionKey>, key: ConnectionKey) -> bool {
    targets.contains(key)
}

pub open spec fn selected(p: Policy, c: Snapshot, targets: Seq<ConnectionKey>) -> bool {
    eligible(p, c) && requested(targets, c.recipient.key)
}

pub open spec fn unique_keys(connections: Seq<Snapshot>) -> bool {
    forall|i: int, j: int| #![trigger connections[i], connections[j]]
        0 <= i < j < connections.len()
        ==> connections[i].recipient.key != connections[j].recipient.key
}

pub open spec fn sound_prefix(
    p: Policy, connections: Seq<Snapshot>, targets: Seq<ConnectionKey>,
    result: Seq<Recipient>, processed: nat,
) -> bool {
    forall|r: int| #![trigger result[r]] 0 <= r < result.len() ==>
        exists|i: int| #![trigger connections[i]] 0 <= i < processed
        && result[r] == connections[i].recipient && selected(p, connections[i], targets)
}

pub open spec fn complete(
    p: Policy, connections: Seq<Snapshot>, targets: Seq<ConnectionKey>, result: Seq<Recipient>,
) -> bool {
    forall|i: int| 0 <= i < connections.len() && eligible(p, #[trigger] connections[i])
        && requested(targets, connections[i].recipient.key)
        ==> result.contains(connections[i].recipient)
}

pub fn target_requested(targets: &[ConnectionKey], key: ConnectionKey) -> (found: bool)
    ensures found == requested(targets@, key),
{
    let mut i = 0;
    while i < targets.len()
        invariant i <= targets.len(),
            forall|j: int| 0 <= j < i ==> targets@[j] != key,
        decreases targets.len() - i,
    {
        if targets[i].id.0 == key.id.0 && targets[i].generation.0 == key.generation.0 {
            return true;
        }
        i += 1;
    }
    false
}

pub fn is_eligible(p: &Policy, c: &Snapshot) -> (allowed: bool)
    ensures allowed == eligible(*p, *c),
{
    let same = c.recipient.key.id.0 == p.sender.id.0
        && c.recipient.key.generation.0 == p.sender.generation.0;
    let mode_ok = match p.kind {
        DeliveryKind::LegacyJson => false,
        DeliveryKind::TargetedJson => p.sender_binary && (!same || !p.no_self_echo),
        DeliveryKind::Ccb1 => p.sender_binary && c.recipient.binary && !same && p.content_size.is_some(),
    };
    let limit_ok = match (p.content_size, c.receive_limit) {
        (Some(size), Some(limit)) => size <= limit,
        _ => true,
    };
    p.sender_live && c.live && c.ready && c.user.0 == p.user.0 && mode_ok
        && (p.kind == DeliveryKind::TargetedJson && same || limit_ok)
}

/// Iterating connection identities, rather than requested targets, deduplicates
/// repeated target names without restricting the input target list.
pub fn select_targeted_recipients(
    p: &Policy, connections: &[Snapshot], targets: &[ConnectionKey],
) -> (result: Vec<Recipient>)
    ensures
        sound_prefix(*p, connections@, targets@, result@, connections.len() as nat),
        complete(*p, connections@, targets@, result@),
        unique_keys(connections@) ==> result@.no_duplicates(),
        result.len() <= connections.len(),
{
    let mut result = Vec::new();
    let mut i = 0;
    while i < connections.len()
        invariant i <= connections.len(), result.len() <= i,
            sound_prefix(*p, connections@, targets@, result@, i as nat),
            forall|j: int| 0 <= j < i && eligible(*p, #[trigger] connections@[j])
                && requested(targets@, connections@[j].recipient.key)
                ==> result@.contains(connections@[j].recipient),
            unique_keys(connections@) ==> result@.no_duplicates(),
        decreases connections.len() - i,
    {
        let ghost before = result@;
        let c = &connections[i];
        if is_eligible(p, c) && target_requested(targets, c.recipient.key) {
            proof { assert(eligible(*p, *c) && requested(targets@, c.recipient.key)); } // EXTENDED_SOUNDNESS
            result.push(c.recipient);
        }
        proof {
            assert forall|r: int| #![trigger result@[r]] 0 <= r < result.len()
                implies exists|j: int| #![trigger connections@[j]] 0 <= j < i + 1
                    && result@[r] == connections@[j].recipient && selected(*p, connections@[j], targets@) by {
                if r < before.len() {
                    let j = choose|j: int| #![auto] 0 <= j < i
                        && before[r] == connections@[j].recipient && selected(*p, connections@[j], targets@);
                    assert(result@[r] == connections@[j].recipient);
                } else { assert(result@[r] == connections@[i as int].recipient); }
            }
            assert(sound_prefix(*p, connections@, targets@, result@, (i + 1) as nat));
            assert forall|j: int| 0 <= j <= i && eligible(*p, #[trigger] connections@[j])
                && requested(targets@, connections@[j].recipient.key)
                implies result@.contains(connections@[j].recipient) by {
                if j < i {
                    let k = choose|k: int| 0 <= k < before.len()
                        && before[k] == connections@[j].recipient;
                    assert(result@[k] == connections@[j].recipient);
                } else { assert(result@[before.len() as int] == connections@[j].recipient); }
            }
        }
        i += 1;
    }
    result
}

pub open spec fn visible(user: UserId, c: Snapshot, updates_only: bool) -> bool {
    c.user == user && c.live && c.ready && (!updates_only || c.updates)
}

pub open spec fn discovery_sound_prefix(
    user: UserId, connections: Seq<Snapshot>, updates_only: bool, result: Seq<Recipient>, processed: nat,
) -> bool {
    forall|r: int| #![trigger result[r]] 0 <= r < result.len() ==>
        exists|i: int| #![trigger connections[i]] 0 <= i < processed
        && result[r] == connections[i].recipient && visible(user, connections[i], updates_only)
}

/// Discovery and update destinations share the same current authorization and
/// subscription rules; update destinations add the explicit opt-in requirement.
pub fn select_discovery(user: UserId, connections: &[Snapshot], updates_only: bool) -> (result: Vec<Recipient>)
    ensures
        discovery_sound_prefix(user, connections@, updates_only, result@, connections.len() as nat),
        forall|i: int| 0 <= i < connections.len() && visible(user, #[trigger] connections@[i], updates_only)
            ==> result@.contains(connections@[i].recipient),
        unique_keys(connections@) ==> result@.no_duplicates(),
        result.len() <= connections.len(),
{
    let mut result = Vec::new();
    let mut i = 0;
    while i < connections.len()
        invariant i <= connections.len(), result.len() <= i,
            discovery_sound_prefix(user, connections@, updates_only, result@, i as nat),
            forall|j: int| 0 <= j < i && visible(user, #[trigger] connections@[j], updates_only)
                ==> result@.contains(connections@[j].recipient),
            unique_keys(connections@) ==> result@.no_duplicates(),
        decreases connections.len() - i,
    {
        let ghost before = result@;
        let c = &connections[i];
        if c.user.0 == user.0 && c.live && c.ready && (!updates_only || c.updates) {
            proof { assert(visible(user, *c, updates_only)); } // DISCOVERY_SOUNDNESS
            result.push(c.recipient);
        }
        proof {
            assert forall|r: int| #![trigger result@[r]] 0 <= r < result.len()
                implies exists|j: int| #![trigger connections@[j]] 0 <= j < i + 1
                    && result@[r] == connections@[j].recipient && visible(user, connections@[j], updates_only) by {
                if r < before.len() {
                    let j = choose|j: int| #![auto] 0 <= j < i
                        && before[r] == connections@[j].recipient && visible(user, connections@[j], updates_only);
                    assert(result@[r] == connections@[j].recipient);
                } else { assert(result@[r] == connections@[i as int].recipient); }
            }
            assert(discovery_sound_prefix(user, connections@, updates_only, result@, (i + 1) as nat));
            assert forall|j: int| 0 <= j <= i && visible(user, #[trigger] connections@[j], updates_only)
                implies result@.contains(connections@[j].recipient) by {
                if j < i {
                    let k = choose|k: int| 0 <= k < before.len() && before[k] == connections@[j].recipient;
                    assert(result@[k] == connections@[j].recipient);
                } else { assert(result@[before.len() as int] == connections@[j].recipient); }
            }
        }
        i += 1;
    }
    result
}

} // verus!
