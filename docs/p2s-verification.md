# Verified targeted P2S core

`routing.rs` and `state.rs` are real library bodies used by both binary and Verus;
legacy recipients.rs remains. See [wire contract](p2s-extensions.md). Later
[per-user indexing](user-routing.md) preserves these semantics with indexed snapshots.

## Independent specifications

routing::eligible defines validity without traversing the collection: valid sender,
same-user valid subscribed recipient, capabilities, echo and receive limit.
requested means exact ConnectionKey membership, including generation; visible
specifies discovery/control destinations.

Targeted JSON requires sender binary capability but permits legacy receivers.
Echo requires sender membership and no opt-out; its receive limit is exempt.
CCB1 requires both binary capabilities and Some(size), never echoes and uses inclusive
limits. Discovery returns ready same-user connections and actual binary capability;
control recipients additionally opt into updates. Capability never creates readiness.

select_targeted_recipients/select_discovery prove soundness, completeness, output
length<=input and conditional uniqueness for unique input keys, without uniqueness
requires. Arbitrary duplicate snapshots have existential soundness. Repeated targets
do not duplicate effects because connection records are selected, not target-list
occurrences. target_requested proves full-key membership; is_eligible is equivalent
to the independent spec. No artificial input-size bound is imposed. u64 comparisons
need no conversion; safe-integer wire normalization is outside Core. None means
unknown size for JSON and disallowed delivery for CCB1, even via internal calls.

## Authoritative state

Core retains login/ownership/generation/subscription invariants.
connect_with_capabilities additionally proves exact options/capabilities on success;
failure/stale/equal generation cannot update them. Legacy connect delegates with
capabilities=false. Extended snapshots prove authoritative membership and unique keys;
therefore Core deliveries have unconditional uniqueness. Original full-slot snapshots
have since been replaced with equivalently complete per-user snapshots.

publish_targeted proves eligible live endpoints/logins/user/readiness/capabilities/
size/kind; exact requested target membership; all eligible requested recipients;
no duplicates; preserved message/size/kind/sender; empty result for nonlive sender.
Calling it with LegacyJson does not accidentally broadcast.

Currentness is exactly present effect eligibility, rechecking generations, logins,
revocation, readiness, capabilities and size. Targets need not be retained: membership
was established when the immutable target key was chosen; replacement keys cannot
inherit it. discover is complete/isolated. recipient_updates returns current opted-in
ready tokens, not bytes; recipient_update_is_current checks full key/login/readiness/
capabilities. Adapter binds tokens to immutable snapshots/revisions and transport admission.

Core readiness means some current subscription. Unsubscribe/new subscribe in the
same generation can make an old connection-level token eligible again; exact queued
SubscriptionId and snapshot revision checks remain adapter responsibilities.
All mutators were reverified. Revoked logins cannot form live keys; both new policies
require live keys. Induction covers arbitrary finite sequences, not a small bounded
client model. Identity history is not reclaimed.

## Runtime models and negative controls

extensions.rs uses independent BTreeMap/BTreeSet intersections of live, ready,
same-user, binary and requested sets, never production selectors/specs as oracle.
It runs 192 sequences of 1–99 commands covering options, subscriptions, disconnect,
fresh logins, generations, one/all revoke, saved snapshots and publications. Each
step compares effects/discovery/control destinations and all saved token currentness.
A matrix covers capabilities, JSON echo/CCB1 no-echo, duplicate/foreign/unknown/stale
targets, None/zero/inclusive/u64::MAX sizes. Legacy models remain.

check_extended_mutations.py modifies only disposable real-package copies. A mutant
must compile, show the intended incorrect runtime behavior and fail the related
proof obligation. Syntax/compilation/timeout/unrelated failures do not count; source
hashes are checked afterward. Thirteen controls remove sender/receiver capability,
allow binary self-echo, ignore target generation, exceed receive limit, omit an
eligible recipient, update without opt-in, discover before readiness, accept stale
control after unsubscribe, accept binary without size, leak to foreign user, deliver
to unsubscribed recipient or duplicate effects. Existing revoked-connect mutation
now targets the delegated connect_with_capabilities body with the same obligation.

## Recorded results

Pinned Verus 0.2026.11.29.f823b28, Rust 1.100.0, vstd 0.0.0-2026-11-29-0413,
aarch64-apple-darwin; runner uses --no-cheating.

| Command | Stage result |
| --- | --- |
| python3 tools/verify_verus.py |93 verified, 0 errors, exit 0|
| cargo test --test extensions --test state --test recipients --locked |24 passed:4+7+13|
| cargo clippy --lib --test extensions --locked -- -D warnings |exit 0|
| python3 tools/check_extended_mutations.py |13/13 runtime witnesses and intended proof failures|
| python3 tools/check_verus_mutations.py |2/2|
| python3 tools/check_state_mutations.py |5/5|

Reports: `reports/extended-mutations-3qfkgadm/summary.json`,
`reports/verus-mutations-g2um7db1/summary.json`, `reports/state-mutations-8eip0554/summary.json`.
Baseline 93/0; new mutants 92 verified/1 error, exit 1 at relevant postconditions,
completeness/discovery assertions or uniqueness invariants; all witnesses exited 0.
These results do not substitute for [network validation](p2s-validation.md).

## Trusted boundary

No new assume/external_body/axioms, disabled obligations or cfg-alternative bodies.
Trust remains Verus/frontend/erasure, SMT, vstd, compiler/stdlib/execution; OOM is not
excluded. Private state, verified constructors and mutators establish well_formed.
Auth/adapter must supply identity, restart namespace, immutable bodies and correct
external-ID mapping; discover receives a trusted UserId.

Proofs exclude codecs/normalization, snapshot serialization/revision/epoch,
queues/clocks/TTL, HTTP/Tokio/network. Separate tests cover ordering/cleanup/writer
interleavings. Snapshot is observation, not permanent authorization. Currentness
must be coordinated with start_send; already admitted bytes may arrive later.
Complete recipient selection does not guarantee successful writes under overflow,
disconnect or absent transport progress.
