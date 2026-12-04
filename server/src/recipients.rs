//! Recipient selection for legacy JSON broadcasts from an authenticated P2S sender.
//!
//! Inputs are an explicit state snapshot, not wire data. See
//! `docs/legacy-recipient-selection.md` for normalization and adapter obligations.
use vstd::prelude::*;

verus! {

/// Opaque internal identity; the adapter must preserve principal equality.
pub type UserId = u64;
/// Opaque connection identity, distinct from an HTTP login or a subscription.
pub type ConnectionId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectionSnapshot {
    pub id: ConnectionId,
    pub user_id: UserId,
    pub login_valid: bool,
    /// At least one installed subscription to /user/queue/cliptext.
    pub subscribed: bool,
    /// None means absent, invalid or explicitly unlimited after normalization.
    pub receive_limit: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegacyPublish {
    pub user_id: UserId,
    pub sender_id: ConnectionId,
    pub sender_login_valid: bool,
    /// CONNECT's exact "true" opt-out, not a recipient preference.
    pub no_self_echo: bool,
    /// Valid metadata.contentSizeBytes; not payload length or UTF-8 length.
    pub content_size: Option<u64>,
}

/// Declarative policy, independent of traversal and result construction.
pub open spec fn eligible(p: LegacyPublish, c: ConnectionSnapshot) -> bool {
    p.sender_login_valid
    && c.user_id == p.user_id
    && c.login_valid
    && c.subscribed
    && (c.id != p.sender_id || !p.no_self_echo)
    && (c.id == p.sender_id || match (p.content_size, c.receive_limit) {
        (Some(size), Some(limit)) => size <= limit,
        _ => true,
    })
}

pub open spec fn unique_ids(connections: Seq<ConnectionSnapshot>) -> bool {
    forall|i: int, j: int| #![trigger connections[i], connections[j]]
        0 <= i < j < connections.len()
        ==> connections[i].id != connections[j].id
}

pub open spec fn sound(
    p: LegacyPublish, connections: Seq<ConnectionSnapshot>, result: Seq<ConnectionId>,
) -> bool {
    sound_prefix(p, connections, result, connections.len())
}

/// The loop only claims soundness for the already processed input prefix.
pub open spec fn sound_prefix(
    p: LegacyPublish, connections: Seq<ConnectionSnapshot>, result: Seq<ConnectionId>,
    processed: nat,
) -> bool {
    forall|r: int| #![trigger result[r]]
        0 <= r < result.len() ==> exists|i: int| #![trigger connections[i]]
        0 <= i < processed
        && result[r] == connections[i].id && eligible(p, connections[i])
}

pub open spec fn complete(
    p: LegacyPublish, connections: Seq<ConnectionSnapshot>, result: Seq<ConnectionId>,
) -> bool {
    forall|i: int| 0 <= i < connections.len() && eligible(p, #[trigger] connections[i])
        ==> result.contains(connections[i].id)
}

/// One executable body for ordinary Rust and Verus; no I/O or clock access.
///
/// Returns IDs in snapshot order. Duplicate input IDs are accepted, but only
/// unique input IDs guarantee a duplicate-free result. No size bound or
/// eligibility precondition is imposed on the snapshot.
pub fn select_legacy_recipients(
    publish: &LegacyPublish,
    connections: &Vec<ConnectionSnapshot>,
) -> (result: Vec<ConnectionId>)
    ensures
        sound(*publish, connections@, result@),
        complete(*publish, connections@, result@),
        unique_ids(connections@) ==> result@.no_duplicates(),
        result.len() <= connections.len(),
{
    let mut result = Vec::new();
    let mut i: usize = 0;
    while i < connections.len()
        invariant
            i <= connections.len(),
            result.len() <= i,
            // Soundness of the processed prefix.
            sound_prefix(*publish, connections@, result@, i as nat),
            // Completeness of the processed prefix.
            forall|j: int| 0 <= j < i && eligible(*publish, #[trigger] connections@[j])
                ==> result@.contains(connections@[j].id),
            unique_ids(connections@) ==> result@.no_duplicates(),
        decreases connections.len() - i,
    {
        let ghost before = result@;
        let c = &connections[i];
        let is_sender = c.id == publish.sender_id;
        let within_limit = match (publish.content_size, c.receive_limit) {
            (Some(size), Some(limit)) => size <= limit,
            _ => true,
        };
        if publish.sender_login_valid
            && c.user_id == publish.user_id
            && c.login_valid
            && c.subscribed
            && (!is_sender || !publish.no_self_echo)
            && (is_sender || within_limit)
        {
            proof { assert(eligible(*publish, *c)); } // SOUNDNESS_STEP
            result.push(c.id);
        }
        proof {
            assert forall|r: int| #![trigger result@[r]]
                0 <= r < result.len() implies exists|j: int| #![trigger connections@[j]]
                0 <= j < i + 1 && result@[r] == connections@[j].id
                && eligible(*publish, connections@[j]) by {
                if r < before.len() {
                    let j = choose|j: int| #![auto] 0 <= j < i
                        && before[r] == connections@[j].id
                        && eligible(*publish, connections@[j]);
                    assert(result@[r] == connections@[j].id);
                } else {
                    assert(result@[r] == connections@[i as int].id);
                }
            }
            assert(sound_prefix(*publish, connections@, result@, (i + 1) as nat));
            assert forall|j: int| 0 <= j <= i
                && eligible(*publish, #[trigger] connections@[j])
                implies result@.contains(connections@[j].id) by {
                if j < i {
                    let k = choose|k: int| 0 <= k < before.len()
                        && before[k] == connections@[j].id;
                    assert(result@[k] == connections@[j].id);
                } else {
                    assert(result@[before.len() as int] == connections@[j].id);
                }
            }
        }
        i += 1;
    }
    result
}

} // verus!
