# Per-user routing indexes

Changes from 685597d:01706f5, aee4837,3f2ea9a on codex/user-routing.
[Independent review](user-routing-review.md) adds canceled-SocketOpen cleanup.
Client/wire policy and Java reference are unchanged. Java P2SDeliveryService.send/
sendBinary already use users.getUser(username).getSessions as a per-user organization.

## Executable path

Authoritative login/connection/subscription tables remain. New
HashMap<u64, Vec<usize>> by_user contains only open connection IDs, and Vec<bool>
subscribed caches readiness per historical slot. Empty buckets are removed; updates
copy only the small affected user's list, never other users' lists. Reconnect keeps
slot/login ownership, updates generation and clears readiness. Disconnect/revoke
remove live IDs; stale commands mutate neither tables nor indexes.

Legacy publish, discovery and updates use only the user's bucket. Targeted JSON/CCB1
resolve full keys directly through slots, reject unknown/stale generations and deduplicate
within the request. The same verified selectors apply ownership, live login/readiness,
capabilities, echo and limits; foreign IDs do not authorize anything.

Network.by_connection maps slot to SocketId, with full generation rechecked on every
lookup for enqueue/discovery/updates. Disconnect removes mappings. Writer still
checks Core token, exact SubscriptionId, revision and login deadlines under the
start_send gate; admitted bytes cannot be recalled.

Global housekeeping previously ran on each publish/admission. Registry.expire now
peeks a BTreeSet<(Instant, LoginId)> and revokes due entries only. Renew removes old
deadlines; revoke removes both records; HTTP touches do not grow the set. WS never
extends TTL. Normal owner commands process exact-ID close notifications. Lease and
writer-lifetime guards add IDs to a shared set before trying the bounded mailbox;
full mailbox cannot lose cleanup. Guard exists before the async block, covering
unpolled writer abort with a live reader. Revoke immediately queues IDs, allowing
next-command capacity cleanup without scheduling the writer.

OpenedSocket also owns a Drop reservation guard between successful oneshot reply
and Lease creation. Cancellation queues the exact ID; synchronous Socket::new
transfers responsibility to Lease. Periodic 20/60s full reap remains as backup,
including abandoned receivers. Heartbeats/control refresh are not disabled.

## Cost and memory

D=open devices of sender; T=explicit targets; R=selected devices; S_r=subscriptions
on selected device; L=live logins. HashMap lookup is expected O(1), not a proved
worst-case hashing bound.

| Operation | Work |
| --- | --- |
| Legacy snapshot/selection |O(D), O(1) readiness per candidate|
| Targeted resolution/selection |O(T²) small-list dedup/membership; O(T) direct slot reads; no global snapshot|
| User discovery/update destinations |O(D)|
| Effect-to-socket |Expected O(1), then exact-generation check|
| Enqueue |O(sum S_r), one MESSAGE per subscription|
| Ordinary admission |O(S_r) installation check, O(1) Core eligibility/readiness; expiry peek O(log L)|
| Bucket mutation |O(D), remove empty buckets|

This is not independence of total server cost from other users. Periodic heartbeat/
refresh/reap, shared owner/revision, actual expiry/revoke, account lifecycle and OS/
allocator remain shared. revoke_login scans historical slots; revoke_user scans
logins. Socket-open user cap and disconnect user-budget cleanup remain global.
Subscription lookup/readiness recomputation on unsubscribe scans subscription history,
not publish/admission. Tombstones remain; these lifecycle paths are outside the stated bounds.

Added memory: roughly 8 bytes/live ID plus Vec capacity, 24-byte Vec+8-byte user key
per map entry plus table overhead; two machine words/live socket plus map overhead;
one readiness byte/historical slot plus capacity; one Instant/LoginId per live login
plus B-tree overhead. Pending-close set deduplicates IDs until next owner command.
HashMap capacity may retain high-water marks. RSS also includes allocator/buffers/
Tokio/SQLite/history and cannot be derived from these field sizes alone.

## Proofs and regressions

well_formed now proves indexed(user, id) iff an existing open slot belongs to user,
with nonempty duplicate-free buckets. Cache equals active subscription existence
for exact current generation. Constructors/all mutators preserve these invariants.
Publish/discovery completeness still ranges over the entire connection table,
not merely a shortened snapshot. Targeted completeness preserves full generation.

Cargo/Verus share bodies; no new assume/external_body/axioms/alternative runtime code.
Trust additionally includes standard vstd HashMap specs with primitive u64 keys,
not custom Hash/Eq assumptions. Auth clocks, adapter map, queues/writer/network remain
tested outside Verus.

New generated checks use 16 users×4 devices and 64 sequences of up to 99 commands,
comparing indexes with full tables after every step. A simple independent global
oracle checks all delivery kinds, foreign/stale/duplicate/unknown targets, lifecycle,
capabilities and limits. Existing state/extension models remain.

Deterministic scaling at 4/64/256/1024 connections yields exactly 4 user-snapshot candidates
and 3 targeted candidates for the same request. Disconnecting foreign users leaves
one bucket; final revoke leaves zero. Historical tables do not grow candidate counts.
These are actual-path counts/loop analysis, not timing assertions or hardware
instruction counts.

New mutations corrupt readiness, omit targeted ID or live index entry; each has a
runtime witness/intended proof failure. Snapshot-owner mutation now corrupts a local
snapshot and demonstrates lost recipient; foreign users are no longer present there.
Target-generation mutation calls target_requested directly because Core independently
rejects stale keys earlier. This is additional defense, not a removed assertion.
[Validation and release A/B evidence](routing-performance.md).
