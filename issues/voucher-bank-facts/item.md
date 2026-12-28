---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: in-progress
priority: high
epic: editable-vouchers
lane: voucher-model
lane_seq: 80
collision: [crates/import]
preparation: ready
---

# Bank events as immutable facts with their own link to a voucher (R4)

## Description


Slice R4 of `issues/editable-vouchers/plan.md`: bank statement entries as observations that never change, a separate link to the voucher that books them, atomic import, and dismissal and reinstatement by a person.

## Acceptance criteria

- [ ] The bank rules in "Storage and proof", "Reference contract" and "Write and command behavior", and the R4 row's required tests, hold, each with a test.
- [ ] Every event has exactly one live owner with its own matching leg, or is explicitly dismissed; the independent verifier proves it from the log.
- [ ] Importing the same statement again changes nothing and reports the current owner or the dismissal.
- [ ] With the gate off nothing changes.
