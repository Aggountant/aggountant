# Focused review: year-end comparatives

GPT-6.3 Astra (`gpt-6-astra`) performed the ordered finder calls on this issue. The final finder call `827258a054ff47bca4a51a9fed73309a` reviewed the final diff of commit `f507dea` against the current `feature/year-end` base `103d4ef`, including the chart-edition work, and returned "No findings." The earlier ordered calls were `552cd4d8c0e64366928bd792cae30906`, `453ae36ff35e46d78b8c1af976c9a0dc`, `ca3f4b3b1df241678f9201819b77cef0`, `de67aacf942742ca8072de1395cd022a` and `bc146c417e334b7896c14d7c43b55a2d`. All six calls were verified as logged under receipt `2026-12-28-llm-review-year-end-comparatives`.

The risk reviewed was silently wrong bookkeeping figures and broken approval or seal binding: a comparison not bound by the approved statement bytes, a sealed previous year or old archive changed, an entered adopted statement accepted when it does not agree, a missing comparison treated as a first year, or a row and subtotal lacking a previous-year figure. No independent verifier was called: this was a routine review, and the local checks and regressions below settled each finding.

## Finding F1 — Entered comparison dates need not immediately precede the closing year (must-fix, high)

Raised by call `552cd4d8c0e64366928bd792cae30906` at `crates/process/src/close_year.rs`. Entered dates were checked for fiscal-year shape and matching year label but not against the closing year's start, so a 2025-01-01..2025-06-30 comparison could be accepted for calendar 2026 while tied to December 2025 opening balances. Fixed by requiring the comparison's end day to be the day before the closing fiscal year starts, and pinned by the entered-comparison test. Call `ca3f4b3b1df241678f9201819b77cef0` then showed the related gap between supplied dates and an explicitly defined previous fiscal year.

## Finding F2 — Rows appearing in only one year had no explicit counterpart (must-fix, high)

Raised by call `552cd4d8c0e64366928bd792cae30906` at `crates/domain/src/statements.rs` and `crates/process/src/close_year.rs`. The comparison copied the prior year's sparse rows and never aligned the two sides, so a current-year row absent last year, or a previous-year row absent this year, lacked a zero counterpart. Fixed by aligning both sides in the pinned layout order before the statements are bound, and by retaining approved zero rows from the hash-verified archive or run state when a later year recomputes the previous year. The two-year test now covers both directions and checks that long-term splits remain correct and are cleared on zero counterparts.

## Finding F3 — A memo row cleared its parent's subtotal marker (must-fix, high)

Raised by call `453ae36ff35e46d78b8c1af976c9a0dc` at `crates/domain/src/statements/pma.rs`. Skipping a memo ("of which") child in the fold also skipped marking its parent as a subtotal, changing the serialized presentation of rows such as `IS-10d` and therefore the hash of historical statements. Fixed so a memo child does not add to its parent but still marks the parent as a subtotal; pinned by a unit test with interest income and by the unchanged-bytes test for statements without a comparison.

## Finding F4 — Entered dates could contradict a defined shorter previous year (must-fix, high)

Raised by call `ca3f4b3b1df241678f9201819b77cef0` at `crates/process/src/close_year.rs`. Explicit comparison dates were not compared with the previous fiscal year from the fiscal calendar, so a calendar-shaped period could replace a defined six-month year and archive it without its actual dates. Fixed by refusing dates that disagree with the calendar's previous year, naming both periods, while allowing external dates when the calendar cannot establish a prior year. Pinned by an entered-comparison regression with a defined six-month previous year.

## Finding F5 — Valid adopted memo disclosures were rejected against opening balances (must-fix, high)

Raised by call `de67aacf942742ca8072de1395cd022a` at `crates/domain/src/statements.rs`. The opening-balance equality check compared every balance row, including non-additive memo rows such as `BS-A-AII1-lease`, which cannot be reconstructed from ledger accounts. Fixed by excluding memo disclosure rows from that equality check while still checking additive parents, totals and the retained-earnings roll; pinned by an entered-comparison test containing a lease memo row.

## Finding F6 — Approved zero rows disappeared from the next comparison (must-fix, high)

Raised by call `bc146c417e334b7896c14d7c43b55a2d` at `crates/process/src/close_year.rs` and `crates/domain/src/statements.rs`. Recomputing a sealed previous year from the ledger dropped zero counterpart rows that had been part of its approved statements, so a row shown in the previous year's statements could disappear from the following comparison when neither year introduced it anew. Fixed by restoring approved zero rows from hash-verified archived or persisted statements before alignment, preserving their presentation; pinned by extending the entered-comparison test through a third close and comparing every archived row.

## Coverage and residual risk

The final tree was checked locally with the full local gate (fmt, clippy, cargo-deny, stable and MSRV 1.89 builds and tests, the user-guide check with the practice month) and focused statement tests covering consecutive-year row-by-row equality, zero counterparts in both directions, maturity splits, entered adopted statements accepted and refused by row, memo disclosures, a reclassified earlier layout with its old archive and seal still verifying, explicit first fiscal year and refused missing input, and non-calendar dates. The final finder call had no remaining candidate. Residual risk is limited to statement layouts or future close inputs outside those cases; the comparison travels in the same bound statement bytes as the figures and the old layout keeps its own projection.
