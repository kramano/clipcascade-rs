# Contributing

Start with [AGENTS.md](AGENTS.md), the [component map](docs/structure.md) and
[compatibility contract](docs/compatibility.md). Keep documentation and comments
in English; do not translate Unicode test vectors or change recorded evidence.

Use the pinned Rust toolchain and lockfile. Run formatting, Clippy and Rust tests
from the [README](README.md). For protocol changes, run the relevant shared
black-box subset against both disposable servers, plus regressions for intentional
reference deviations. For core changes, run Verus and relevant mutation checks.
Do not report an old test count as a new result.

Describe the behavior changed, why, the commands actually run, their outcomes and
remaining limitations. Keep Java source and release pins intact unless updating
the reference is the explicit task. Standard infrastructure should use suitable
libraries; application-specific protocol and revocation rules remain explicit.

Changes are distributed under GPL-3.0-only, subject to retained third-party
licenses. Do not include real credentials or clipboard contents in commits,
logs, fixtures or examples. Use synthetic data in disposable test instances.
