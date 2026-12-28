# Result: year-end-rerun-after-reject

Implemented the rerun and single-open-run rules. A new close-year run reuses
the original posting date of each adjustment (depreciation, accrual or
correction) already sealed under its natural key and attributed to the same
year, so replay does not duplicate vouchers or hit `IDEMPOTENCY_KEY_REUSE`
even after the next January is closed. New adjustments in the rerun post to
the currently open adjustment period. If the adjustment period closes while
`ApproveAdjustments` waits, unsealed entries move to the new open period, the
persisted posting period is updated, and the gate stays answerable; a changed
amount for an already sealed adjustment is refused before a run is created or
before the gate answer is recorded with `CLOSE_YEAR_ADJUSTMENT_CHANGED`,
naming the voucher and telling the user to add a new adjustment. Starting a
second open close-year run for the same fiscal year is refused with
`CLOSE_YEAR_ALREADY_OPEN`, naming the existing run and the commands to
continue or reject it. A crash between gate answer and sealing resumes.

## How verified

- `scripts/ci-local.sh` passed (fmt, clippy, cargo-deny, stable and MSRV 1.89 builds
  and tests, user guide including site build and practice month).
- New process tests cover reject → close next January → rerun with the same
  input (no duplicates), rerun with an added accrual, changed amount refused at
  start and while a gate is open with the original input still sealing the
  year, one open run per year, crash between gate answer and sealing resuming,
  a period closed while `ApproveAdjustments` waits, and replay of old half-up
  depreciation including the zero-truncation edge.
- Review: `review.md`, `assessment.md` (GPT-6.3 Astra finder + continuation,
  call IDs `136248d6b67c40259c404d700f50333e` and
  `0b09ded0fc774b4ba4a56aa4f7270637`; model-performance receipt
  `2026-12-28-llm-review-year-end-checks-and-rerun`). The findings belonging to
  this issue, F2–F4, were fixed in `938557c` and `63be7a4` with regression
  tests; the combined review's F1 belongs to `year-end-blocking-checks`.

## Decisions for later review

- **Open-run detection:** `start_close_year` scans existing run entries and
  reads close-year state by year (falling back to the run's period when state
  is unreadable), refusing with `CLOSE_YEAR_ALREADY_OPEN` and a preview blocker.
  Alternative: a fiscal-store flag; rejected because Runs are process state and
  fiscal state does not own process lifecycle. This is single-user sequential,
  so no cross-process lock was added beyond the existing lease/one-run rule.
- **Posting-date resolution:** existing sealed keys keep their sealed posting
  date; unsealed keys use `current_adjustment_period` at approval/sealing time
  and the state file is updated. Alternative: refuse when the original period
  closed; rejected because closing the next January between a rejection and
  rerun is an expected workflow. The gate hash does not include posting dates,
  so moving an unsealed adjustment preserves the approved content.
- **Changed-amount detection:** compares the request hash of the draft built
  with the existing voucher's posting date against the sealed voucher's
  `request_hash`; if equal it replays, otherwise `CLOSE_YEAR_ADJUSTMENT_CHANGED`.
  For legacy half-up depreciation only, a one-cent difference (and a zero-line
  truncation) matching `legacy_depreciation_line` is accepted and reused so a
  pre-upgrade rejected run remains completable. Alternative: store prior
  rounding provenance in voucher bodies; rejected as a voucher-format change
  outside this issue.
- **Error codes:** chose `CLOSE_YEAR_ADJUSTMENT_CHANGED` and
  `CLOSE_YEAR_ALREADY_OPEN`, distinct from PR #30's
  `CLOSE_VAT_UNCOMPUTABLE` and `CLOSE_WRONG_SIGN_BALANCE`, and documented them
  in the guide error tables.

## Not included

No concurrent multi-process start lock was added (single-user v1 model); the
existing lease still protects a single run. No voucher format or store
migration was changed.
