---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: open
priority: high
epic: editable-vouchers
lane: voucher-model
lane_seq: 90
collision: [crates/process]
preparation: ready
blocked_by: ['@voucher-reversal-conversion']
---

# Receipts, payroll and year close refer to vouchers by ID (R5)

## Description


Slice R5 of `issues/editable-vouchers/plan.md`: process effects, obligations, matches and year attribution refer to a voucher by ID and version, with producer and dependency gates that survive a crash.

## Acceptance criteria

- [ ] The R5 row's completion criterion and required tests hold, each with a test.
- [ ] A crash between posting and its dependent effect is completed on resume, never repeated and never lost.
- [ ] The independent verifier folds old and new attributions and refuses a second one for the same voucher.
- [ ] With the gate off nothing changes.
