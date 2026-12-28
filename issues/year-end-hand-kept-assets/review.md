# Review: year-end-hand-kept-assets

The proposal in `666b0d9` was read as a reader who did not write it and judged
on the built binary in fresh synthetic homes (Esimerkki Oy, machine 10 000.00
on `1150`, made-up amounts). The approach — one stated closing value on the
asset input, stored without a class, with the register comparison unchanged —
was kept; the defects were in what it left unstated or mis-said. The changes
were then covered by the two reviews recorded in
`issues/year-end-review-findings/review.md`.

## Findings

### H1 — A carried asset without a class gave no warning when nothing was booked

- **Severity:** should-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`close_year_warnings_for`).
- **Evidence:** Closing 2024 with the machine at 9 000.00 and reopening 2025 with
  `{"year": 2025}` accepted the close with no warning; the machine at 0.00
  repeated the warning every later year once added.
- **Impact:** A forgotten depreciation or disposal looked like a clean close.
- **Fix:** `CLOSE_YEAR_ASSET_NOT_DEPRECIATED` in the dry run and every gate,
  excluding a fully written-off asset at 0.00. Tests cover both the warning and
  the zero-value case.

### H2 — An asset not depreciated at all still had to name depreciation accounts

- **Severity:** should-fix; confidence high.
- **Location:** `crates/domain/src/closeyear.rs` (`AssetInput`, `AssetYear`,
  `compute_depreciation`).
- **Evidence:** A classless asset with `book_value_end` equal to its opening value
  could not be given without `expense_account` and `accumulated_account`.
- **Impact:** The guide's own path for an asset the company does not depreciate
  could not be written down.
- **Fix:** both accounts became optional on the input and stored register
  (skipped from JSON when absent, so earlier registers still serialize byte for
  byte); they are required only when the run books a depreciation line, with the
  named code `ASSET_DEPRECIATION_ACCOUNTS_REQUIRED` otherwise. Tests cover the
  classless no-depreciation asset, carrying it, and the refusal with its remedy.

### H3 — An already sealed rounded-up depreciation needed a tested way through

- **Severity:** must-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`reconcile_existing_depreciation`).
- **Evidence:** A rejected run from an older build could have sealed a half-up
  amount (or, after the remainder rule, the last straight-line year's floored
  amount) that the new calculation did not reproduce. A later review found the
  last-year and stated-value cases; both are fixed in `cf6fe06`.
- **Impact:** A rejected year had no completable rerun in those cases.
- **Fix:** reconcile against both historical calculations from the effective
  asset facts, preserve an explicitly stated closing value, and cover both the
  unchanged replay and the reversal/correction path with tests.

## Scope and residual risk

The original three cases were reproduced on the built binary in fresh synthetic
homes: hand-kept depreciation sealed and verified, a first 10-month year sealed
with its asset and the next year computed again, and a rejected 2 500.00
depreciation replayed byte-identically with its reversal and correction. Later
turns of the same binary also verified the long first year, the legacy
zero-line cases, the mistyped-opening route and the new warnings. The one
one-directional format consequence — a build older than the proposal cannot read
a register holding a classless asset — remains as the proposal documented; sealed
years from earlier builds keep their bytes and verify. No per-account register
matching, new asset classes or proration were added.
