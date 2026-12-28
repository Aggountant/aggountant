---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: done
priority: high
lane: voucher-model
lane_seq: 10
collision: [crates/ledger, crates/process]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# Read one verified snapshot of the books per computation

## Problem

A report, export or VAT preview fetches vouchers one by one, and every fetch verifies the whole hash chain again. The work grows with the square of the number of vouchers: in a synthetic ledger 1 000 vouchers take about 2 s and 4 000 about 50 s. The VAT preview also fetches the vouchers behind its attention items after it has computed the figures, so once vouchers can change, figures and attention items could describe different states of the books.

## Expected

- One computation (a report, a journal export, a VAT preview, year statements) reads one verified snapshot and takes every voucher it needs from it.
- Reading a single voucher by number or natural key does not decode the whole ledger more than once.
- VAT preview figures and attention items come from the same snapshot.
- An approval and the submission that follows it do **not** share a snapshot: the fresh read after an approval is a safety check and stays.
- No check gets weaker: a broken chain is refused exactly where it is refused today, with the same error code. No store format or schema change. Output stays byte for byte the same.

## Acceptance criteria

- [x] A test proves that the number of full verifications in a report, an export and a VAT preview does not depend on the number of vouchers. Count the operations; do not assert on wall-clock time.
- [x] `result.md` has before and after timings for 1 000 and 4 000 synthetic vouchers.
- [x] Tests with a tampered voucher show that every changed read path still refuses it.
- [x] All existing tests pass without changed expectations.

## Resolution

### 2026-12-28T10:18:17Z · @agent

Implemented the verified book snapshot: reports, journal export, VAT preview and close-year statements read one verified snapshot and take every voucher read from it; single-voucher reads load one row; VAT preview figures and attention items share that snapshot while the post-approval safety read stays fresh. Operation-count and tampered-voucher tests pass, review finding fixed in 92eccb0, and scripts/ci-local.sh is green.
