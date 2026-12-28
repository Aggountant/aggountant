---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
epic: editable-vouchers
lane: voucher-model
lane_seq: 70
collision: [crates/ledger]
preparation: ready
closed: 2026-12-28
closed_by: agent
---

# The period close confirms voucher numbers (R3)

## Description


Slice R3 of `issues/editable-vouchers/plan.md`: the conditional number preview, and permanent numbers assigned in the same transaction as the period close, bound to what was approved.

## Acceptance criteria

- [x] The behaviour in "What the number promises" and the R3 row's required tests hold, each with a test.
- [x] A preview is never accepted as a reference and never appears in an export or a permanent field.
- [x] The independent verifier recomputes membership, order and the previous maximum from the state at that time, and refuses omitted, duplicate, early, reassigned and swapped numbers, also when the resulting series is dense.
- [x] A crash or a retry leaves either an open period without numbers or a closed one with all of them.
- [x] With the gate off nothing changes.
