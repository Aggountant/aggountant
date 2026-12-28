# Result: year-end-blocking-checks

Implemented the blocking checks and warnings for month/year close. The current
date is injected through `ProcessEngine`'s clock (`open_at`/`with_clock` and
clock-taking methods), so tests and callers do not depend on the wall clock.
Month/quarter closes refuse on or before the last day with `PERIOD_NOT_ENDED`;
fiscal-year starts refuse with `CLOSE_YEAR_BLOCKED` and the stable blocker
`year-not-ended`, both naming the first possible day.

`close-year start` and `--dry-run` compare the planned fixed-asset register
closing book value with the fixed-asset accounts after this run's planned
entries, excluding non-depreciable land/advances (`1060`, `1100`, `1190`) and
investments (`12xx`). A mismatch is blocked with `asset-register-mismatch`,
giving the accounts, ledger balance, register value, difference and what to
check; fixed-asset balances with no register get the same refusal with
guidance. Depreciation rounds down to the cent. Negative equity
(`CLOSE_YEAR_NEGATIVE_EQUITY`) and unfiled VAT periods
(`CLOSE_YEAR_VAT_UNFILED`) are warnings in the dry run, start output and every
open gate view; they never block. Dry run and real run share the same blocker
computation.

## How verified

- `scripts/ci-local.sh` passed (fmt, clippy, cargo-deny, stable and MSRV 1.89 builds
  and tests, user guide including site build and practice month).
- New process tests cover the Esimerkki Oy C/D disposal example, naming D as
  removed, no-register guidance, month and calendar/non-calendar year date
  boundaries, the 2 812.50 x 25 % = 703.12 rounding, warnings at dry run and
  gate, and non-depreciable land not blocking a close.
- Domain unit test `depreciation_rounds_down_to_the_cent` covers truncation;
  `verify` tests confirm existing sealed years remain valid.
- Review: `review.md`, `assessment.md` (GPT-6.3 Astra finder + continuation,
  call IDs `136248d6b67c40259c404d700f50333e` and
  `0b09ded0fc774b4ba4a56aa4f7270637`; model-performance receipt
  `2026-12-28-llm-review-year-end-checks-and-rerun`). The finding belonging to
  this issue, F1 (non-depreciable assets blocked the close), was fixed in
  `938557c` with register-scope wording in `6e654e8` and `5956b29`; the other
  findings of the combined review belong to `year-end-rerun-after-reject`.

## Decisions for later review

- **Clock injection:** the engine stores a `Clock` (`open_at`/`open_with_clock`
  and `with_clock`), with `_at`/`_with_clock` method variants, rather than an
  environment variable. Production uses `SystemClock` and Finnish local dates.
  Alternative: pass a clock to every deadline-checked call; rejected because
  the engine already had an injectable clock for durable waits and existing
  callers stay unchanged.
- **Fixed-asset account scope:** accounts `10xx`, `11xx` and `13xx` are
  reconciled, minus the chart's non-depreciable `1060`, `1100`, and `1190`;
  `12xx` investments are outside the depreciation register. Alternative: add an
  acquisition-account field to `AssetInput` or add zero-rate asset classes;
  rejected to keep the input schema and rate policy unchanged for this issue.
- **Register comparison grain:** compares the total net book value of the
  depreciable fixed-asset accounts with the register closing total, while naming
  the involved accounts and their ledger balances in the refusal. Alternative:
  per-account register mapping; not possible without the asset acquisition
  account in the register.
- **Warnings outside the gate hash:** warnings are reported in `CloseYearPreview`,
  `CloseYearStart` and `CloseYearGateView` but are not hashed into the existing
  approval content, so gates opened by older builds keep their hashes. This is
  why warnings cannot alter the approved statement/register content.
- **Legacy rounding compatibility:** a rejected run's already sealed half-up
  depreciation (including one that now truncates to zero) is replayed from its
  sealed amount rather than treated as changed input; a genuinely changed draft
  still differs by request hash and is refused. Alternative: only accept new
  rounding and force manual correction; rejected because it leaves a rejected
  year close impossible to finish.

## Not included

Asset disposals, tax book values and non-12-month fiscal-year depreciation
were left out as the issue states. Statement layout and chart data were not
edited (owned by the parallel statements worker).
