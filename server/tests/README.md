# Internal integration tests

These tests call the actual server library. `recipients.rs`, `state.rs` and
`extensions.rs` cover snapshots and synchronous transitions. HTTP/auth tests compile
into the binary from `src/auth.rs` and `src/http_tests.rs`. Network checks use
`tools/run_rust.py --suite all` from the repository; stage results are in
[the repository documentation](https://github.com/kramano/clipcascade-rs/blob/main/docs/p2s-validation.md).

Extensions model capabilities, readiness, discovery snapshots, targets, reconnect
and revocation. CCB1 tests use independent wire vectors/arbitrary bytes/lengths;
`delivery_extended_tests.rs` uses a controlled Sink and real owner for JSON/CCB1/update
queues and admission. Historical original suites are described below.

## Recipient selection

```sh
cargo test -p clipcascade-rs --test recipients --locked
```

Nine scenarios cover empty input, ownership, multiple connections, login validity,
subscription readiness, echo/opt-out, unknown size and receive-limit boundaries.
Size4 against limits 1/3/4 matches independently stated network expectations.
Four properties use 512 cases each: constructed recipient classes and reversed input
order, arbitrary echo limits, unknown sizes and revoked-sender rejection. Expected
results never call the implementation predicate. Generators bound size for runtime,
not the function/proof domain. Sizes span u64 including 0,2^53−1, u64::MAX. Wire
normalization belongs to separate adapter tests. Slice inputs do not require owned Vecs.

## State transitions

```sh
cargo test -p clipcascade-rs --test state --locked
```

The original six scenarios plus one property passed 7/7 on 2026-12-04. They cover
empty/missing state and identity extremes; multiple users/logins/connections and
subscriptions; limits/opt-out; reconnect/stale events/repeated disconnect; unchanged
options on duplicate connect; terminal generation; one/all-login revoke; auth-event
replay/conflict/fresh authentication; effect validity at both endpoints and wrong
LoginIds; unsubscribe/resubscribe; missing/conflicting/future handles as explicit no-ops.

The independent oracle uses BTreeMap for logins/connections and BTreeSet for history
and subscriptions. It intersects live same-user subscribers, removes opt-out and
oversized recipients with echo exemption, and never calls selectors/specs/transitions
or copies Vec traversal.

The property runs 256 sequences of 1–159 commands after an initial configuration of
three logins, two users and four connections. Each case/shrink creates a new Core/model.
Current/old/next handles come from the model, including maximal generation. Each
step compares status, full observed state, effect sets and uniqueness. Mutations
recheck saved Deliver effects; extra publishes from every slot's current/old handles
observe routing even when the generated action was not publish. Limits/sizes include
None, small values, 2^53−1 and u64::MAX. Tests do not allocate usize::MAX tables or
prove OOM recovery. They do not establish transport admission or actual clipboard delivery.

## HTTP/auth concurrency

```sh
cargo test --bin clipcascade-rs --locked
cargo test --workspace --locked
```

At the initial HTTP stage, the binary had10 auth and 5 Router tests (later stages
add more). Auth scenarios covered stale Argon2 results after password change,
registration before/after revoke, logout, deletion, roles/disabled/case rules,
SQLite failure without revoke, durable credentials/restart, explicit-time expiry
and 30 Java whitespace cases checked on OpenJDK 25.0.2. A property compares independent
epoch/login state after 128 sequences of 1–99 actions against real Registry/Core.

Router tests exercise cookies/config, header-over-form CSRF precedence, no sessions
on health/assets, and bodies paused after real auth/CSRF middleware. Another request
completes logout/password change, then a oneshot releases the body. The stale mutation
must fail; saved old sessions cannot restore access or change the correct password.
These exercise actual Router/session libraries/SQLite/Core without random sleeps,
but are not Verus proofs of the async stack. Shared Python tests remain independent
of this crate.
