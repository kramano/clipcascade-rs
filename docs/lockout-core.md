# Synchronous login-attempt policy

Status: synchronous production policy, now called by the
[HTTP integration](http-lockout-integration.md). Auth, database, cookie, Tokio and
IP extraction are separately tested adapter code, outside this core proof.
The original core-stage results below remain historical.

## Contract selected before implementation

Reference source: `2f027d88b2a6b4f77d2b100840072df17343d3d8`.
[manifest](../reference/java/manifest.json) independently pins the v3.5.1 release
JAR; no source-to-JAR reproducibility is assumed. Source inspection covers
`BruteForceProtectionService`, `UserAccessTracker`, `IpAttemptDetails`, `Timeout`,
`TimeUtility`, `UserPrincipal`, `MyUserDetailsService`, success handler and security
configuration. Java defaults: 15 distinct IPs, 30 attempts per IP, 60 seconds base,
scaling factor 2. These are policy defaults, not enabled Rust HTTP configuration.

Java records an attempt in `UserPrincipal.isAccountNonLocked`, before password
comparison. Unknown usernames fail repository lookup before that hook and are not
tracked. Keys are case-sensitive usernames and the IP resolver's string result.
No failure callback increments the counter. An attempt while user-locked returns
false without recording an IP. Otherwise its IP enters the distinct set. A set
size **greater than** the limit clears that set, sets a user deadline and denies
the triggering attempt. An existing per-IP lock denies without incrementing.
Otherwise attempts increment; reaching `>= maxAttemptsPerIp` resets attempts,
increments lock count, sets `now + base * (count * factor)`, and **still allows the
triggering attempt**. Lock expiration is strictly `deadline < now`, so equality
remains blocked. Success clears the entire distinct set and removes only the
successful IP's counters/deadline, preserving other IPs and the user deadline.
Admin unlock clears all deadlines, preserving counters, lock counts and distinct
IPs. Cleanup removes only empty, unlocked user trackers; nonempty IP histories
never age out in the inspected service. Per-user locks serialize individual
methods, not password verification plus the later success callback.

Chosen Rust extensions/corrections: track valid unknown names too; fail closed on
capacity/exhaustion; use explicit optional deadlines (time zero is valid); reject
invalid zero configuration; saturate duration/deadline/counter arithmetic. An
overflow must never turn a future deadline into an already expired one. A stale
success must never clear more recent state or admit a login. A single-use ticket
identifies the latest admitted attempt; a subsequent attempt with valid config,
unlock or successful cleanup of that user invalidates it. Other users do not invalidate it. Password failures
need no callback. IP threshold and strict expiration semantics are preserved.

Cleanup may forget inactive history only after the configured idle retention and
when **every** user/IP deadline is expired. This explicit bounded-retention policy
differs from Java; capacity pressure itself never evicts anything. Denied new
allocations fail closed. Allocation caps are checked before insertion. Time is
seconds in `u64`; attempt, accepted success and unlock store the maximum of
incoming time and that user's stored time. Other no-op operations do not advance the stored clock.
Cleanup compares against that same maximum without updating it on refusal.
Rollback therefore cannot regress the stored clock or shorten a new lockout.
At `u64::MAX`, a saturated deadline remains blocked until explicit admin unlock.

## API and bounded storage

`lockout::Core` owns reusable user and IP slots, with a process-wide, nonreused
`u64` ticket serial. `Config` is explicit on `attempt`, `success`, `unlock` and
`cleanup`; all take explicit time. No hidden clock or async work exists.
`Decision::Allow(Ticket)` authorizes password verification, **not a login**.
`success` accepts a ticket only once and only while it is still the user's latest
admitted attempt. Wrong passwords need no further policy transition. Callers
cannot construct tickets or mutate the tables through safe public APIs.

User keys are collision-free `u64` handles for the **canonical login username**,
not database account IDs or lossy username hashes. Unknown valid names need keys
too. The adapter owns case-sensitive normalization and bounded interning. Keep a
handle bound to the same name while its user slot is live; reclaim the mapping
only after successful cleanup. Tickets remain distinct even if a freed numeric
handle is reused. Replacing the entire Core requires cancelling/discarding all
old callbacks; serial namespaces must never be mixed between instances.

IP keys are `u128` canonical addresses (for example IPv6 octets and canonically
mapped IPv4). Equivalent textual spellings must map to one key. Do not combine
IPv4/IPv6 domains with a collision-prone hash. These handles make memory per slot
bounded independently of attacker-supplied string lengths. `max_ips` bounds IP
records **globally**, while `unique_ips` bounds the per-user distinct set. They
are separate controls. Caps bound table lengths; allocator/Vec capacity rounding
may reserve extra space and must be included in the adapter's byte budget. The
tables scan linearly and reuse dead slots; they do not append permanent history. Allocation never follows the ticket serial.

Keep capacity limits fixed for a Core lifetime. For a table initially within its
cap, every attempt preserves that bound; dropping a cap below an existing table's
high-water size neither shrinks nor evicts it. Other positive settings can change
between calls: stored absolute deadlines remain intact, subsequent escalation
uses the new values, and cleanup uses the supplied retention. Zero values are
invalid and all operations then leave state unchanged. Capacity and invalid
configuration are explicit denial reasons, not bypasses. At serial exhaustion,
new attempts permanently fail closed; unlock/cleanup cannot reset the serial.

A user entry can remain after an IP-allocation denial. Schedule cleanup for all
live user keys, including unknown names and empty trackers. Cleanup is bounded
by a caller-chosen number of users per pass. It refuses removal at the exact
retention boundary, at any active deadline, and on clock rollback. Dead slots
retain bounded old scalar data but are not live and are overwritten on reuse.
This policy deliberately trades availability under a full table for preserving
active protection. Resource pressure cannot silently authorize a password check.
Allocator failure remains Rust's allocator behavior; the caps bound requested
storage, not successful physical allocation.

## Callback and adapter obligations

1. Derive the IP from a trusted peer/proxy policy. The inspected Java resolver
   accepts caller-controlled forwarding headers; no such trust is inherited here.
2. Bound username length, intern tables, request queues and simultaneous password
   hashing. Refuse new names when the bounded registry cannot allocate a key.
3. Serialize Core transitions with authoritative account/version decisions.
   Run `attempt` before password verification for existing **and unknown** valid
   usernames. Check password and enabled/version state through the auth backend.
4. For a correct password, atomically recheck credentials/version, call `success`,
   and admit the login only if it returns true. Unlock and cleanup participate in
   that same serialization. There must be no unprotected success-to-admission gap.
5. A subsequent same-user attempt (including a lock/capacity denial), admin unlock,
   successful cleanup or a prior success makes an old callback inert. Foreign-user
   activity does not. A no-op cleanup and invalid config do not invalidate tickets.
   There is no failure callback, caller-provided event ID or per-attempt allocation.
6. Account rename/delete, process restart, persistence and multi-instance policy
   need explicit adapter decisions. No promise of durable lockouts is made here.

## Reference evidence and deviations

The release JAR's SHA-256 was verified against the unchanged manifest:
`9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
A direct disposable service probe on OpenJDK 25.0.2 called the real pinned JAR
classes, using the non-cache tracker and the resolver's no-request fallback IP.
It did not start HTTP, access a database, change the JAR or modify the source.
Its source is [LockoutReferenceProbe.java](../tools/lockout-reference/LockoutReferenceProbe.java).
The retained local output is `reports/lockout-reference/probe.log`.
All ten assertions passed, including these three assertions of **wrong** behavior:

| Confirmed JAR behavior | Rust contract / regression |
| --- | --- |
| A late `removeIpDetails` clears a newer IP lock | Latest single-use ticket required; stale success is a no-op |
| Positive `Integer.MAX_VALUE` base times factor 2 becomes an expired deadline | Saturating wide multiplication/addition, with boundary tests |
| Success after tracker deletion throws `NullPointerException` | Missing/recreated user cannot accept the old ticket |

The probe also confirms threshold admission, subsequent denial and preservation
of escalation/counters by unlock. Bytecode inspection of the JAR's Spring
`AbstractUserDetailsAuthenticationProvider` and `DaoAuthenticationProvider`
confirms user retrieval, prechecks, then `PasswordEncoder.matches`; no claim of
an HTTP compatibility run is made. Source inspection separately establishes
unique-IP ordering, exact expiration, success reset and cleanup. Unknown-name
tracking, explicit time-zero behavior, invalid-config rejection, bounded capacity
and idle-retention cleanup are intentional policy extensions, not all classified
as demonstrated Java defects. Ehcache eviction, heap tuning and exports are out
of scope.

To repeat the JAR probe, verify the manifest hash first, then extract only into a
disposable directory (the example uses the ignored report directory):

```sh
mkdir -p reports/lockout-reference
# JAR is the already verified artifact; source/JAR pins must not be changed.
unzip -q "$JAR" 'BOOT-INF/classes/*' 'BOOT-INF/lib/*' -d reports/lockout-reference
javac -cp 'reports/lockout-reference/BOOT-INF/classes:reports/lockout-reference/BOOT-INF/lib/*' \
  -d reports/lockout-reference tools/lockout-reference/LockoutReferenceProbe.java
java -cp 'reports/lockout-reference:reports/lockout-reference/BOOT-INF/classes:reports/lockout-reference/BOOT-INF/lib/*' \
  LockoutReferenceProbe
```

## Verification scope

The actual `server/src/lockout.rs` bodies are exported by the production library
root and checked with `--no-cheating`. There is no proof-only implementation,
`assume`, `external_body`, alternative cfg implementation or new axiom. Public
transition preconditions require `well_formed`, established by new/default and
preserved by every transition; fields are private. The invariant covers unique
live user and (user, IP) keys, live IP ownership and ticket ownership/serial bounds.

Proved properties include exact saturation, effective-time monotonicity, strict
lock expiration, unique-IP overflow, per-IP threshold/counter/escalation/deadline
updates and their storage by `attempt`, exact whole-attempt allow/deny predicate,
user-wide lock establishment, fresh ticket issuance, table
bounds, isolation of foreign live keys, exact success acceptance/single use,
exact successful IP/seen reset, unlock preserving other fields, and safe cleanup eligibility
plus removal. Slot update helpers prove preservation and allocation decisions.
The reset helper proves all changed fields, not just an abstract companion model.

The independent proptest oracle uses maps, a distinct-IP set, and histories of
attempts/lock events instead of slots, `seen` flags and scalar counters. It never
calls implementation predicates or arithmetic helpers. It compares every live
user/IP record after each command, including denial, stale success and reuse.
There are 256 generated sequences of 1–249 commands, with small capacity limits,
arbitrary forward/backward time and `u64::MAX`. Fixed regressions separately
exercise arithmetic extremes and serial exhaustion that short traces cannot reach.
No lockout test sleeps.

Limits: verification trusts Verus/vstd/Rust and allocation specifications. It does
not prove the source of username/IP identities, correct passwords, trusted proxy
configuration, account lookup timing, HTTP responses, DB atomicity, persistence,
async scheduling, fairness or absence of allocator failure. Serial exhaustion
and all arithmetic are defined; this does not imply infinite service availability.
The proof is unbounded over finite well-formed states, while generated test
budgets are finite. Reference service probes are not shared black-box tests.

## Integration points

The only shared production-file change is `pub mod lockout` in `server/src/lib.rs`;
it is necessary for consumers, Cargo tests and the existing whole-library Verus
entry point. Existing proof bodies, adapters, shared runners, dependency files,
README, plans and CI workflows remain unchanged.

Integration review should include this export alongside other branches' exports,
run normal Cargo/Verus checks, and add `python3 tools/check_lockout_mutations.py`
to the appropriate existing proof CI job. Keep `cargo fetch --locked` before
offline witnesses and the existing macos-15 setup. This new runner also performs
an explicit fetch, and uses its own report-specific Cargo target directory.
The Java probe is optional reference evidence and needs a compatible JDK, not a
new dependency of the production build. Connecting login/admin unlock and adding
HTTP/proxy tests are a **separate** task; this change does not complete stage 3.

Fresh command results and named negative controls are recorded in
[the validation report](lockout-core-mutations.md).
