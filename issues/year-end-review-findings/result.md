# Result: year-end-review-findings

Implemented the remaining year-close review findings and reviewed the
hand-kept-assets proposal in place on the built binary.

## What changed

- A carried asset without a class whose depreciation was not booked gives the
  warning `CLOSE_YEAR_ASSET_NOT_DEPRECIATED` in the dry run and at every gate;
  a fully written-off asset at 0.00 is excluded. An asset not depreciated at all
  may omit `expense_account` and `accumulated_account`; a computed line without
  them is refused with `ASSET_DEPRECIATION_ACCOUNTS_REQUIRED`. Both accounts are
  optional in `AssetInput`/`AssetYear` and omitted from JSON when absent, so
  earlier registers keep their bytes.
- Fixed-asset accounts outside the register's scope (land, advances and
  investments on `1060`, `1100`, `1190`, `12xx`) warn as
  `CLOSE_YEAR_ASSET_OUTSIDE_REGISTER`, with the account names and balances; the
  guide, status, input help and blocker guidance say not to put them in
  `assets`.
- Historical sealed depreciation is replayed from both older calculations
  without the last-year cent remainder (truncation and the older half-up rule),
  matched by the complete draft request hash. A stated `book_value_end` is
  preserved during reconciliation, including the legacy zero-line case, and a
  reversed or replay-only computed depreciation is not written into sealed
  `liitetiedot`. A legacy mistyped opening value has a documented and tested
  route: old asset unchanged at `book_value_end` 0.00, reverse its voucher, and
  give the real asset under a new `asset_id`.
- A straight-line plan's last year takes the cent remainder, so the asset
  reaches zero on plan. Every refusal that names a remedy names one that works
  when followed literally; tests cover each remedy, short and long non-12-month
  years, and the historical rounding cases.
- The maturity notice lists current balances (`accounts`) and long-term
  balances (`long_term_accounts`) and says the instalment of a long-term balance
  due within one year must be reclassified; investments `1800`/`1810` are no
  longer listed as receivables. A leaf row that carries its own postings and
  has only an empty placeholder child is not marked `subtotal`, so summing
  non-subtotal rows gives the statement totals.
- The guide (fi, en), `close-year start --help`, error catalogue, status page,
  bundled `close-year` skill and `CHANGELOG.md` describe the paths for short and
  long non-12-month years, depreciation kept by hand, the old rounded-up
  adjustment, the mistyped-opening route, and generic stock-change (`4100`),
  dividend (`8010`) and impairment (`6100`) accounts and wrong-side balances
  that are refused.
- The review records of `year-end-blocking-checks` and `year-end-rerun-after-reject`
  are separated and cite commits that exist on the branch. The month-not-ended
  rule is one helper (`period_not_ended_message`) used by both preview and start.
- A pre-existing date-sensitive CLI test (`run_payroll_cli`) that closed future
  periods was moved to ended periods so the gate stays green on the current date.

## How verified

- Built binary in fresh synthetic homes (Esimerkki Oy, made-up amounts) checked
  the three original hand-kept-assets cases and the carry-forward: case 1 sealed
  at 9 000.00, the 10-month first year sealed at 8 000.00, case 3 kept the
  sealed 2 500.00 voucher byte-identical and sealed the corrected year, and 2025
  showed the carried-asset warning until restated. Case 4 confirmed the warning
  for land on `1100` and an asset with no depreciation accounts closing.
- `scripts/ci-local.sh` passed on the final code: fmt, clippy, cargo-deny, stable
  and MSRV 1.89 builds and tests, and the user-guide check including the site
  build and practice month. Two intermediate gate runs failed (a clippy range
  pattern lint and the date-sensitive payroll test above) and both were fixed
  before the green run.
- First review (GPT-6.3 Astra finder + continuation, calls
  `232f4c4819fb42e7a108263c6a94444a` and `7ad130d98ff2422e893807bf6a0bb4fc`)
  found two confirmed defects, fixed in `cf6fe06`. Independent second review
  (Claude Opus `claude-opus-5-6`, call `35f571d9e30f4e978c14c84a50116b4a`)
  found five confirmed defects, fixed in `1b030c9`. Review and assessment are in
  `review.md`, `assessment.md` and `assessment.json`; model-performance receipt
  `2026-12-28-llm-review-year-end-review-findings`.

## Decisions for later review

- **Warning names and scope.** `CLOSE_YEAR_ASSET_NOT_DEPRECIATED` excludes
  zero-value assets and `CLOSE_YEAR_ASSET_OUTSIDE_REGISTER` covers every
  fixed-asset account outside the register comparison (non-depreciable
  `1060`/`1100`/`1190` and investments `12xx`). Alternative: warn only for
  non-depreciable accounts; rejected because investments are outside the
  register too and a forgotten balance there matters as much.
- **Accounts are optional only when no line is booked.** An asset with no class
  or a fully depreciated asset may omit both depreciation accounts; any line
  the run books requires them with its own error code. Alternative: make them
  optional always; rejected because a booked voucher would have no account.
- **Remainder rule is straight-line only.** The plan length `100/rate` is used
  only when it is a whole number of years; reducing-balance plans still clamp at
  the remaining value. Alternative: apply a remainder threshold to both methods;
  rejected because reducing-balance has no finite plan year.
- **Legacy replay matches historical drafts.** Reconcile tries the old
  truncation and half-up calculations without remainder absorption and requires
  one request hash to equal the sealed voucher; a stated closing value is never
  overwritten by reconciliation. Alternative: store rounding provenance in new
  vouchers; rejected as a format change outside this issue.
- **Maturity notice grows a field.** `long_term_accounts` is defaulted and
  skipped when empty, so a previously sealed notice deserializes and reserializes
  with the same bytes; the notice appears when either list is non-empty.
  Alternative: replace `accounts` with a classified list; rejected because it
  would change sealed JSON. Investments are excluded by walking row ancestry,
  not by string prefix (`BS-A-BIII` shared the `BS-A-BII` prefix).
- **Subtotal flag ignores empty placeholder children.** A row with its own
  postings is a leaf for summation; a child that contributes no visible or
  non-zero figure no longer marks its parent `subtotal`. Alternative: drop the
  lease placeholder rows from the layout data; rejected because the statutory
  labels are still needed for future postings.
- **Month-not-ended rule unified.** `period_not_ended_message` is the single
  predicate and message used by preview and start. Alternative: keep two copies;
  rejected because they had already drifted into duplicate wording.
- **Payroll period test dates.** The CLI test now uses earnings in 2025-12 and
  payment in 2026-01 (ended periods) instead of 2026-12/2027-01. Alternative:
  add a test-only clock flag/env to the CLI; rejected because the branch's
  clock-injection decision keeps production on the system clock and other CLI
  tests were already moved to past dates.

## Not included

Per-account register matching, new asset classes, proration for non-12-month
fiscal years, an explicit maturity split input (`@year-end-maturity-input`), a
new chart edition, and upgrades of older builds to read classless registers.
