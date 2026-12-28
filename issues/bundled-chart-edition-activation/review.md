# Plan review: bundled chart activation

Independent finder `claude-opus-5-6`, call `0af2f4c8bca0457c96760d77ba6e194f`, against `ead0152` and pre-revision plan SHA-256 `bf35df0a6a7f8fe981c2f0eac439597dc9248a3a7a1a70410f9f71923487dfc6`. The short model selector was rejected before a call; the exact id worked. One requested design review plus local checks, not a review of a migration implementation. Main risk: a safe-looking global selection could change old evidence or prevent completing a close.

## F1 — must fix, high: overlapping statements

“Follow the dates” proposed splitting a bank statement at the boundary. `crates/import/src/lib.rs:185,496` fixes posting date to the transaction and requires assignment coverage. The documented overlapping import at `docs/user/en/tasks/import-bank-statement.md:82` could be impossible without another bank export. Use per-entry versions within the existing atomic batch.

## F2 — should fix, high: two upgrade rules for one file

“How to ship B”, step 2, made the sidecar create-only without settling the reverse-charge extension exception in `crates/ledger/AGENTS.md:35–66`. A later extension under the same chart digest would leave stale roles, or conflict with an updated bootstrap copy. Either handle retired versions as one coherent update or freeze the new format explicitly.

## F3 — should fix, high confidence in behavior: January before December close

“One selection” allowed only later boundaries. After one January B booking, undo is rightly unavailable but the prior open year's close can no longer adopt B. The attribution guard would then reject its new tax account. Allow extending the last B selection earlier under the same proof without changing January.

## F4 — should fix, high confidence in lookups: report traces and export

“Follow the dates” did not cover independent lookups at `crates/ledger/src/reports.rs:180,328,518` and `journal_export.rs:251`. A new account such as 8310 could pass statement computation but fail its source trace or name lookup. Route policy as well as chart and test both outputs.

No dropped candidates or unresolved review claims. The finder also checked the legacy reader fence, whole-file role hash, cutover derivation, account coverage and ADR-8, not the statutory sources. No software was built or exercised; crash and replay behavior still need the implementation tests in the plan.
