---
created: 2026-12-01
updated: 2026-12-22
type: bug
status: open
priority: normal
provenance: other
provenance_detail: taskfleet worker residual from vat-unfiled-correction-tie
source_ref: taskfleet:01m8sq7m1svqwbbmacedtpvct3/residual:manual-filing-clock
originating_run: 01m8sq7m1svqwbbmacedtpvct3
originating_run_kind: spinoff
lane: vat-filing
lane_seq: 50
collision: [crates/process/tests/it/file_vat_replacement.rs]
preparation: ready
---

# Manual VAT filings still judge unfiled corrections by wall-clock order (residual flaky tests)

## Description

## Problem

`unfiled_vat_corrections` (`crates/process/src/file_vat/status.rs`) decides
which correction vouchers the VAT return in force covers. Since
`vat-unfiled-correction-tie`, a return a `file-vat` Run sent is judged by the
voucher-source fingerprint the Run was approved with, with no clock. A
manually recorded filing (`file-vat complete-manual`, `complete-manual
--replacement`) records nothing about what it covered, so it still goes
through `Ledger::vat_corrections_sealed_after`: a correction counts as
unfiled when its `sealed_at` is later than the filing's `recorded_at`. Both
are wall-clock readings.

On a host whose wall clock is stepped (an aarch64 Linux guest under Apple
virtualization was measured stepping CLOCK_REALTIME back about 105 ms every
20 s), a correction sealed within a step of the recording can be placed on
the wrong side. In a real home the two are separate human actions far apart,
so this is not a realistic status defect; the effect is a flaky gate. These
tests seal a correction and record a filing a few milliseconds apart and can
still fail at random on such a host:

- `crates/process/tests/file_vat_replacement.rs`,
  `a_replacement_made_in_omavero_is_recorded_with_its_evidence`
- `crates/ledger/tests/vat_replacement.rs`,
  `corrections_are_listed_by_when_they_were_sealed`

## Expected

A manual filing knows what it covered without a clock, for example by
recording the period's VAT voucher count or the voucher-source fingerprint
with the filing (an additive column on `period_transition`, so a store
migration), after which status and the tests no longer depend on wall-clock
order. Alternatively, accept the residual and make the two tests independent
of seal-time order.

## Decisions

### 2026-12-22T10:37:05Z · @jarimustonen

Accept the residual and make the two tests independent of seal-time order. No store migration: in a real home the two actions are far apart.
