# Working on Rust ClipCascade

The goal is a compatible client protocol with an independent Rust implementation.
Component boundaries: [docs/structure.md](docs/structure.md); contract and coverage:
[docs/compatibility.md](docs/compatibility.md). Plans are not implemented features.

Java is a source of observable behavior, not an unconditional correctness oracle.
A difference from Java does not by itself establish a Rust defect. Do not port
confirmed Java bugs: determine correct behavior from requirements and invariants,
add a regression and document the intentional deviation. Do not weaken checks to
force equal results or modify the Java reference.

## Project skills

Read only instructions relevant to the task:

- Porting Java behavior or checking compatibility:
  [.agents/skills/port-from-java/SKILL.md](.agents/skills/port-from-java/SKILL.md).
- Verus specifications, proofs and integration:
  [.agents/skills/verus-verification/SKILL.md](.agents/skills/verus-verification/SKILL.md).
- Requested interactive explanation of a diff, commit or PR:
  [.agents/skills/explain-diff-html/SKILL.md](.agents/skills/explain-diff-html/SKILL.md).

Skills support the current request; they do not start the entire development plan.
Do not automatically create an HTML explanation after each change. Use the first
two skills when a task concerns both protocol behavior and proofs.

Keep the Java reference in `reference/java/`: do not delete or modify the submodule
to make Rust tests pass. Shared black-box checks are independent of server language.
Verus checks real core code; separate tests cover network integration.

Maintain repository documentation and code comments in English. Preserve original
third-party sources, licenses, recorded evidence and Unicode test inputs.
