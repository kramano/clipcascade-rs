---
name: verus-verification
description: Write and check Verus specifications for the actual synchronous Rust ClipCascade core. Use for recipient selection, state-transition invariants, assumptions and proof failures; not automatically for every Rust change.
license: MIT; see LICENSE
---

# Verus for the ClipCascade core

Read the [verification plan](../../../docs/verification.md) and relevant
[contract](../../../docs/compatibility.md). Recipient selection and state transitions
are integrated; Kani is not a prerequisite. Do not expand the task to verifying
the entire server.

## Link to executable code

Locate the function, callers, types and existing specifications in `server/`.
Compare against the chosen diff base. Adding a proof must preserve executable
semantics unless the task includes a behavior fix.

Prove the body the server calls. Do not conditionally compile different runtime
and Verus bodies. A mathematical specification is appropriate only with an
established link to the actual representation/function. Proving a copy does not
prove production code. Keep spec/proof adjacent; do not add runtime ghost work
merely to satisfy the solver.

## Contract before proof

Specify results independently of implementation steps. State the input domain,
meaningful success/error cases and the origin of preconditions. Recipient selection
requires soundness (every selected connection is eligible, including ownership),
completeness (every eligible candidate is selected) and no duplicates under a
justified unique-input-ID condition.

Eligibility includes the implemented profile's valid logins, ready subscriptions,
echo/opt-out, capabilities and sizes. Do not extend a simplified proof's claims
to uncovered rules. Use processed-prefix invariants and a decreasing measure;
do not bound connection count for solver convenience.

Cover empty input, all/none eligible, sender echo, foreign users and boundary sizes.
Do not exclude valid cases through `requires`. Identify the adapter check or caller
invariant establishing each precondition. For state transitions, prove initialization
and invariant preservation for every covered command; name uncovered transitions.
Stale generations must not modify replacements; revocation forbids new admission,
not recall of bytes already sent. Fairness, queues, writers and effect execution
need separate arguments/tests.

## Trust boundaries and failures

Prefer existing vstd/specifications to new axioms. Distinguish verified bodies,
`external_body`, external specifications and unchecked code. Explain the reason,
scope and consequence of each assumption; remove trust replaced by a body proof.

Do not fix failures by weakening `ensures`, using `assume(false)`, excluding valid
inputs or moving the whole target to `external_body`. Check concrete inputs,
machine arithmetic, representation links and helper contracts. Minimize unsupported
code; call an unknown cause unknown. Reproduce translation failures on the pinned
version with the offending operation/type. A passing simplification is not a reproduction.

## Running and reporting

Inspect checkout runners, pins and proof targets first. The integrated commands are:

```sh
python3 tools/verify_verus.py --install  # explicit tool installation only
python3 tools/verify_verus.py
python3 tools/check_verus_mutations.py
python3 tools/check_state_mutations.py
python3 tools/check_extended_mutations.py
```

Pins are in `tools/verus-toolchain.json` and `rust-toolchain.toml`. Normal verification
is offline. Do not substitute Regorus-specific `cargo xtask`/`cargo verus` commands.
An unavailable tool means the check was not run.

Run a focused proof after changing a contract/body and also ordinary Rust builds
and relevant runtime tests. For first or substantially changed properties, make
isolated negative mutations: admit a foreign user to break soundness; return an
empty result despite an eligible recipient to break completeness. Ensure the
intended obligation fails, not compilation. Never leave mutations in production.

Report function and revision/diff, properties, preconditions, trust boundary,
versions/target, command/exit status, obligations and limitations. Timeout, unknown
or skipped work is not proof. Successful core verification is not HTTP/STOMP or
whole-async-server compatibility.

## Provenance

Project adaptation dated 2026-12-04, translated and refreshed for publication:
[Microsoft Regorus, verus-verification](https://github.com/microsoft/regorus/blob/a9b1eea2ff3ce64d07e042135c5de3c0bde8a137/.github/skills/verus-verification/SKILL.md).
The [MIT license](LICENSE) is retained. Regorus Number/BigInt details, local paths
and commands were replaced with ClipCascade recipients, sessions, generations and
verification criteria.
