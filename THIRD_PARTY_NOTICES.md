# Licensing and provenance

Rust ClipCascade is distributed under GPL-3.0-only; see [LICENSE](LICENSE).
Copyright (C) 2026 Rust ClipCascade contributors.

This is a Rust port of [ClipCascade](https://github.com/Sathvik-Rao/ClipCascade)
by Sathvik Rao Poladi, not an official upstream release. The port was developed
and modified in November–December 2026. It introduces a Rust server, Verus
specifications, compatibility tests and development/measurement tools.
The reference source is pinned to `2f027d88b2a6b4f77d2b100840072df17343d3d8`.
The independently pinned release JAR is documented in `reference/java/manifest.json`;
this is not a claim that the JAR was reproducibly built from that source commit.

## Separately licensed material

| Material | License and attribution | Location |
| --- | --- | --- |
| Unmodified ClipCascade reference | GPLv3; Sathvik Rao Poladi and upstream contributors | `reference/java/upstream/` submodule, with its original licenses and notices |
| js-sha3 0.8.0 | MIT; Copyright 2015–2018 Chen, Yi-Cyuan | `server/assets/sha3.min.js`, original header and `server/assets/js-sha3.LICENSE` |
| Adapted port-from-java skill | BSD-3-Clause; Copyright (c) 2026-Present, rewrite.rs | `.agents/skills/port-from-java/LICENSE`; pinned source in `SKILL.md` |
| Adapted verus-verification skill | MIT; Copyright (c) Microsoft Corporation | `.agents/skills/verus-verification/LICENSE`; pinned source in `SKILL.md` |

The `explain-diff-html` skill was written for this project, inspired by Geoffrey
Litt's explain-diff gist. Its source link is recorded in the skill. The gist and
its comments are not vendored.

The project license does not replace the original notices of the components
above. Keep those notices when redistributing the relevant files. Java artifacts,
desktop application binaries and downloaded verification tools are not included
in this repository or the server's Cargo package.

## Dependencies and binary releases

Cargo dependencies are pinned in `Cargo.lock` and retain their own licenses.
Python development dependencies likewise retain their licenses. They are fetched
separately; their source trees are not vendored in this repository.

When distributing a built executable or container, include the notices required
by the actual bundled dependencies and provide its Corresponding Source under
GPLv3, including the build materials needed for that release. This file is a
source/provenance index, not an exhaustive notice bundle for a future binary
release. The server Cargo archive includes the MIT notice for bundled js-sha3.
