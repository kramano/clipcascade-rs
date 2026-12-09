# Release preparation

The prepared package/binary is `clipcascade-rs` version 0.1.0, with Rust library name
`clipcascade_rs`. The intended repository is
[github.com/kramano/clipcascade-rs](https://github.com/kramano/clipcascade-rs).
Setting repository metadata does not create that repository or publish the crate.
The name was available when checked on 2026-12-09; it is not reserved by a local build.

The package uses GPL-3.0-only, includes the full GPL, README, third-party/asset notices,
source, tests, embedded migrations/assets and Cargo.lock. Explicit manifest inclusion
keeps Java reference, Python tooling, experimental reports, local databases and
credentials outside the crate. The binary is the primary deliverable; the core
library API is experimental and unstable. No precompiled release binaries are
prepared by this workflow.

## Local gates

From a clean release commit:

```sh
cargo fmt --all -- --check
rustfmt --edition 2024 --check server/src/account_session_tests.rs server/src/delivery_account_session_tests.rs
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
.venv/bin/python tools/run_rust.py --suite all
.venv/bin/python tools/run_rust.py --suite regressions
.venv/bin/python tools/check_http_lifecycle.py
node tools/check_login_asset.cjs
python3 tools/verify_verus.py
python3 tools/check_verus_mutations.py
python3 tools/check_state_mutations.py
python3 tools/check_extended_mutations.py
python3 tools/check_p2p_mutations.py
cargo package -p clipcascade-rs --list --locked
cargo package -p clipcascade-rs --locked
cargo publish -p clipcascade-rs --dry-run --locked
```

`cargo package` verifies by rebuilding the extracted archive. Inspect its file list
and install the extracted package with `cargo install --path PATH --locked --root
/tmp/clipcascade-install-check`; start it with a disposable database/password, verify
health/login and stop it cleanly. A workspace build alone does not establish that
packaged assets/migrations are present. Dry-run is not upload and does not reserve
the name or establish account permission to publish.

Shared protocol assertions were previously run against the pinned Java reference;
rerun it for protocol changes. Separate Java regressions intentionally fail and
must not be folded into an apparently successful all run. Historical hashes/logs
and Unicode vectors remain unchanged even if they contain the old executable name.
New runs must identify their actual revision and package.

## Hosted checks

`.github/workflows/check.yml` prepares Linux Rust quality/package checks and macOS
full protocol/lifecycle/Verus/mutation checks. macOS is intentional: the harness
includes a macOS-only resource-unit test and the runner rejects skipped tests.
The workflow requires no publish secrets and performs no upload. A committed workflow
is not evidence of successful hosted CI; inspect actual runs after GitHub publication.
The checksum-pinned [checkout action](https://github.com/actions/checkout/tree/3d3c42e5aac5ba805825da76410c181273ba90b1)
uses read-only permissions and does not retain credentials.

## Preparation validation (2026-12-09)

Local checks on macOS arm64 passed for the package/source at `14f2815`:

| Check | Result |
| --- | --- |
| Rust formatting and Clippy with warnings denied | Passed |
| Rust workspace tests | 125 passed |
| Full Rust protocol and harness suite | 277 passed, no skips |
| Correct-behavior regressions | 10 passed |
| HTTP/WebSocket lifecycle checks | 6 passed |
| Browser SHA3 asset vectors | 3 passed |
| Verus | 99 verified, 0 errors |
| Negative proof mutations with runtime witnesses | 23/23 detected |
| Crate archive rebuild and publication dry-run | Passed; 31 packaged files |
| Installation from the extracted crate | Passed |

The installed executable passed health, login/CSRF/identity, embedded JavaScript,
database migration/bootstrap, logout and clean shutdown checks with disposable
runtime data. Serde, serde_core and serde_derive were updated from the yanked
1.0.229 release to 1.0.230; Rust tests, Clippy, the full network suite, regressions
and package installation were rerun afterward. The synchronous core and proof
bodies were unchanged by that dependency update.

Python emitted its existing urllib3/LibreSSL compatibility warning; these runs
used loopback HTTP. Historical Java comparisons and official desktop-client
results were not rerun for this packaging change. Hosted CI and installation
from crates.io remain untested until publication. Local diagnostic logs are
ignored under `reports/publication/`; they are not shipped in the crate.

## Publication, as a separate authorized action

Create the agreed GitHub repository and push reviewed history with the unchanged
submodule pointer and notices. Confirm the public README/source links work, hosted
checks pass, package contents match the reviewed commit and the name is still free.
Use a crates.io account/token with appropriate rights, then publish the reviewed
version. Update the README's unpublished status only after registry confirmation.

After publication, users can install with `cargo install clipcascade-rs --locked`.
Check installation from the registry before advertising that command as tested.
Crate publication is not a production-readiness claim. For future precompiled binary
releases, additionally prepare applicable dependency notices and GPL Corresponding
Source; the source-package notices do not replace that work.
