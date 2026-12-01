---
created: 2026-12-01
updated: 2026-12-01
type: bug
status: fixed
priority: high
lane: vat-filing
lane_seq: 5
collision: [crates/process/src/file_vat.rs]
closed: 2026-12-01
closed_by: worker
commits:
- hash: 74a1447
  summary: decide unfiled corrections by the approved voucher set
- hash: fa77ba0
  summary: count only the Run that recorded the filing in force
---

# file-vat status: unfiled-correction cutoff compares timestamps that can tie (flaky gate)

## Problem

`crates/process/tests/it/file_vat_replacement.rs`,
`a_replacement_is_previewed_approved_sent_and_receipted_beside_the_first`,
fails intermittently (about one run in seven on an aarch64 host) at
`assert!(shown.unfiled_corrections.is_empty())`. The code it covers has not
changed recently, so this is an existing nondeterminism, and it makes
`scripts/ci-local.sh` fail at random for every worker.

`unfiled_vat_corrections` (`crates/process/src/file_vat/status.rs`) takes a
cutoff from the in-force filing's `recorded_at` and the submit effect's
journal timestamp, and `Ledger::vat_corrections_sealed_after`
(`crates/ledger/src/lib.rs`) counts a correction voucher whose `sealed_at` is
strictly later. The likely cause is that timestamps from different clocks or
precisions (voucher seal time, journal event time, filing record time) are
compared, so a correction sealed before the filing can appear "after" it. If
that is the cause, `file-vat status` could also name a correction as unfiled
in a real home and invite a needless replacement return.

## Expected

- Find the cause and make the decision deterministic, preferably by an order
  that does not depend on wall-clock ties (for example the voucher number or
  sequence the filing covered), not by sleeping in the test.
- If the defect can reach `file-vat status` in a real home, say so in the
  result and add a regression test reproducing the tie deterministically.

## Acceptance criteria

- [x] The test passes 200 consecutive runs.
- [x] Root cause and whether production status could be affected stated in
      the result.
- [x] No change to stored filings, vouchers or hashes; no store migration.

## Decisions

### 2026-12-01T21:12:26Z · @conductor

Conductor 2026-12-01: accepted at the head of vat-filing because it fails the shared gate at random and may mislead file-vat status; found while gating the integrated main.

## Resolution

### 2026-12-01T21:53:32Z · @worker

Root cause: the gate host's wall clock steps back ~105 ms every 20 s; status compared seal and dispatch wall-clock times. Run-sent returns are now judged by the approved voucher-source fingerprint (no clock). Production exposure needs a seal within one clock step of dispatch; not realistic, now removed for Run-sent returns. See result.md.
