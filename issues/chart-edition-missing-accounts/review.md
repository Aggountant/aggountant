# Review: second chart edition missing accounts

Finder `gpt-6-astra`, call `e5e4b4ce77e84a2ea18480db4a8a0376` (wrapper attempt `4e5c6518e98e435ab78729c707687052`), reviewed commit `5e60abf` against `f86ba3f`. The finder asked for the diff and status as a context request; the host answered it locally from `git show f86ba3f:crates/domain/src/statements/pma.rs` and the current tree, and the two candidates were confirmed without calling a verifier (routine rigor, local evidence sufficient). Both were fixed in `08d0314` with regression tests.

Risk reviewed: edition B's unpublished accounts, mappings, digest and role sidecar may be wrong or may change edition A's output, and the new refusal and memo rules must not lose bookkeeping figures. Scope inspected: the complete diff `f86ba3f..5e60abf`, the frozen `pma-rows-a.json` baseline, `fi-general-2026.json`, PMA/KPA data and the statement projection. No builds or tests were run by the finder.

## F1 — Maturity notice wording drifted edition A's statement bytes

**Should-fix · High confidence · CONFIRMED and fixed**

Location: `crates/domain/src/statements/pma.rs` (`project`, maturity notice).

The previous maturity notice sentence was replaced unconditionally, so an
edition-A year with a maturity notice would recompute to different canonical
statement bytes and a different statement hash. Local check:
`git show f86ba3f:crates/domain/src/statements/pma.rs` had the old sentence;
`5e60abf` had the new one. Impact: a close awaiting `ApproveStatements` on an
unchanged A home could fail the recomputed-versus-stored binding. Fix in
`08d0314`: edition A's exact old notice text is kept when the chart has none of
the new long-term accounts (`1701` and `1723`); charts carrying them name the
new accounts. `edition_a_maturity_notice_text_is_frozen` pins the old text.

## F2 — Nonzero group memo could show without its zero-valued parent

**Should-fix · High confidence · CONFIRMED and fixed**

Location: `crates/domain/src/statements/pma.rs` (`project`, memo-parent
contribution, and `fold`).

Adding a memo row's amount to its parent did not mark the parent visible. If
offsetting balances made the parent total zero, `fold` skipped the memo child
for propagation and left a visible "of which" row without the item it belongs
to. Local check: with debit and credit balances on `8000` and `8050` the parent
`IS-10d` stayed hidden while `IS-10d-group` showed 50.00. Fix in `08d0314`: a
nonzero memo contribution marks its parent visible without marking it a subtotal
or adding the amount twice. `b_memo_parent_stays_visible_when_its_balances_offset`
covers the offsetting case.

## Dropped candidates

None.

## Coverage and residual risk

The finder read the changed source and data as far as its read-only tools
allowed; the host verified both candidates and ran the focused domain, ledger,
process, CLI and full local CI gates after the fixes. Not reviewed: the
economic advisability of numbers beyond the checked PMA rows, and future
editions. No unresolved review uncertainty remains.
