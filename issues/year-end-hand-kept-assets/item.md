---
created: 2026-12-28
updated: 2026-12-28
type: bug
reporter: akonan
status: fixed
priority: high
related: ['@year-end-blocking-checks']
closed: 2026-12-28
closed_by: agent
---

# Year close refuses correctly kept books whose depreciation the register does not compute

## Description

## Problem

The year close refuses when the fixed-asset register's total book value differs from the projected balance of the fixed-asset accounts (`asset-register-mismatch`, @year-end-blocking-checks). The register can only hold an asset whose depreciation the run computes at its class's maximum rate, so three correctly kept sets of books have no input that passes. Reproduced on the built binary with Esimerkki Oy (1234567-1) and made-up amounts:

1. **Depreciation kept by hand.** Machine 10 000.00 on `1150`, no `assets`, a correction `6000/1160` of 1 000.00: refused, ledger 9 000.00 against register 0.00. This is the path the user guide and the `close-year start` input help tell a company to take when it depreciates less than the maximum or follows another plan.
2. **A first fiscal year that is not 12 months.** With `assets` the run refuses because rates are annual and tells the user to give the depreciation as a correction and leave `assets` out; doing that is refused with `asset-register-mismatch`. The two refusals point at each other.
3. **A rejected run that already sealed a wrong depreciation voucher.** Changing the asset class is refused (`CLOSE_YEAR_ADJUSTMENT_CHANGED`), leaving the asset out is refused as a voucher outside the plan, the remedy the message advises (include it all the same and reverse it with a correction) is refused with `asset-register-mismatch`, and `removed_assets` is refused because no earlier register holds the asset.

## Expected

- Each of the three has a stated way through, and the dry run and the real run agree on it.
- The check keeps its purpose: a register that silently disagrees with the books is still refused, to the cent.
- A home that passes today gets the same result, and a year sealed by an earlier build is still read.
- An asset whose depreciation is kept by hand is carried into the next year at its stored book value.
- A sealed voucher is neither edited nor deleted.

## Not included

Matching the register to the books account by account, new asset classes, and proration of rates for a fiscal year that is not 12 months.

## Acceptance criteria

- [x] One integration test per case, each including the dry run agreeing with the real run.
- [x] A two-year test: an asset kept by hand closes year N and opens year N+1 at the stored book value.
- [x] A test of the shape 'equipment in the books, empty register' with its refusal.
- [x] New refusals have their own error codes, explained by `aggountant explain` in Finnish and English.
- [x] The user guide and the input help describe the path that works.

## Agent Runs

### 2026-12-28T13:25:35Z · @agent

Proposal for the author of the year-close pull request, on branch `proposal/asset-register-way-through`; not reviewed and not merged. Implemented as `plan.md` describes.

Verified on the built binary with Esimerkki Oy homes and made-up amounts (machine 10 000.00 on `1150`):

- Case 1, fiscal 2025: asset without class, `book_value_end` 9 000.00, correction `6000/1160` 1 000.00. Before: `asset-register-mismatch` (ledger 9 000.00, register 0.00). After: the dry run and the start give the same register, the year seals, `voucher verify` ok.
- Case 2, first fiscal year 2025-03-01..2025-12-31: before, a classed asset and the advised correction each refused. After: asset without class at 8 000.00 with a correction of 2 000.00 seals the year; a classed asset is still refused and the refusal names this input.
- Case 3, a rejected run that sealed 2 500.00: before, every input refused. After: the same classed asset with `book_value_end` 9 000.00, a reversal of 2 500.00 and a correction of 1 000.00 seals the year; the sealed depreciation voucher is byte-identical before and after and is booked once.
- Carry-forward: 2024 closed with the asset at 9 000.00; 2025 opens it at 9 000.00 with nothing computed, refuses a correction of 1 000.00 that the register is not told about, and seals at 8 000.00 when the asset is restated with that value.
- A home whose 2024 was sealed by the `main` build (register with `asset_class`): the 2025 dry run is byte-identical before and after this change, and 2025 seals from the carried 7 500.00.

Gates: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `scripts/check-user-guide.sh` and `cargo test --workspace` pass.

Open for whoever judges it: a carried asset without a class closes a later year with no depreciation and no warning when nothing is booked for it; an asset without a class still has to name an expense and an accumulated-depreciation account; a build older than this change cannot read a register that holds an asset without a class. No review report or assessment is beside the issue yet.

## Resolution

### 2026-12-28T14:36:55Z · @agent

Reviewed on the built binary in fresh synthetic homes, corrected as recorded in review.md, result.md and assessment.md; implemented and gated in c31cfa8, cf6fe06 and 1b030c9.
