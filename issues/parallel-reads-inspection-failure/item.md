---
created: 2026-12-28
updated: 2026-12-28
type: bug
status: fixed
priority: high
epic: editable-vouchers
preparation: ready
lane: voucher-model
lane_seq: 101
collision: [crates/ledger]
closed: 2026-12-28
closed_by: agent
---

# Parallel reads fail with STORE_INSPECTION_FAILED

## Description

Two commands that only read, started at the same time on one home, make each other fail: `STORE_INSPECTION_FAILED: SQLite files changed during inspection`. About one run in three fails when two reads start together. An agent does this as a matter of course, for example when it reads two vouchers at once, and the message says that something is wrong with the books.

The schema check that runs before a home is opened compares the SQLite files before and after, and another reader creates and removes the side files. The present release has no such check and reads in parallel without failures.

## Acceptance criteria

- [x] Any number of parallel reads on a trial home and on an ordinary home succeed, as does a read beside a writer.
- [x] The check still changes nothing in a home it refuses, and still refuses a store of another schema.
- [x] A test starts several real processes at once, many times, on both kinds of home, with a read-only and a writing mix. It fails without the fix.
- [x] `doctor` keeps its own strict inspection, or shares the fix; the reason is written down.

## Resolution

### 2026-12-28T17:32:13Z · @agent

Fixed parallel SQLite inspection and pre-open schema guard; authenticated by the real-process test on ordinary and trial homes and the full local gate.
