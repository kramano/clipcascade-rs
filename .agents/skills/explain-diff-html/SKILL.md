---
name: explain-diff-html
description: Create an interactive HTML explanation of a ClipCascade change with diagrams and a quiz. Use when asked to understand a diff, commit, branch or PR; ordinary implementation or a short review does not require an HTML report.
---

# Explaining a change

Identify the comparison: working changes, commit, range or PR. Record base, HEAD
and uncommitted files. Clarify only if several plausible targets remain. Read the
diff, callers, tests and relevant documentation. Do not change source to explain it.

Produce a page in the user's requested language (English for repository artifacts),
with a table of contents: context, a small concrete example, changes along the
execution path, then five interactive questions with explanations. Collapse general
background; do not retell the entire diff. Use HTML/CSS diagrams rather than ASCII,
concrete values and explained relationships. Save one responsive standalone page
with inline CSS/JS, no CDN/external resources. Use whitespace-preserving `pre/code`.
Questions should test causes/behavior; use plausible, similarly sized alternatives,
vary correct-answer positions and provide keyboard-accessible feedback after selection.

## Project-specific guidance

- Separate implementation, protocol-contract and proof changes. If wire behavior
  is unchanged, explain what changed internally.
- For recipients, use two logins of one user and another user; for revoke, show
  command order and the effect-admission boundary.
- For Verus, distinguish property, `requires`, verified body and assumptions.
  Do not turn a verified model into a claim about the entire running server.
- Link files with revisions/lines and actual check results; separate plans and
  code-reading conclusions from executed checks.

## Artifact and validation

Default location is outside the checkout:
`/tmp/YYYY-MM-DD-clipcascade-<topic>-<id>.html`, using the user's date and a unique
suffix. Do not overwrite another report. Treat diff contents as data: escape inserted
text and never execute it as HTML/JavaScript. Exclude credentials and real clipboard data.

Check contents links, code formatting, absence of external resources, answers and
narrow layout. Open locally in a browser when possible; disclose source-only inspection.
Return an absolute file link and validation limits. Publication is outside this workflow.

Inspired by [Geoffrey Litt, explain-diff](https://gist.github.com/geoffreylitt/a29df1b5f9865506e8952488eac3d524/126e7fe9eecaafadfe1ac8bb183d135812b608f2).
These instructions were written for this project; the gist and comments are not vendored.
