---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
epic: editable-vouchers
preparation: ready
lane: voucher-model
lane_seq: 85
collision: [crates/ledger]
closed: 2026-12-28
closed_by: agent
---

# Convert the voucher journal to reversals and immutable numbers (R4a)

## Description

Slice R4a of `issues/editable-vouchers/plan.md`: convert the landed slices R1-R4 to the rewritten plan before R5 builds on them. They store an edit as a new content version under the same ID and assign numbers only at close. The plan now reverses the old entry and posts the new one in one changeset. A voucher gets the next number of one series when posted; its number never changes and is never given to another voucher.

## Acceptance criteria

- [x] Editing, splitting, merging, voiding, undo and bank dismissal reverse every retired entry exactly once and post every result as a fresh entry; the whole changeset is stored or nothing is.
- [x] A reversal cancels every account and VAT field of its target to the cent for every posting shape, and a reader that adds all signed rows gets the live totals.
- [x] On posting a slot gets the next number of the series (highest ever assigned plus one); the number survives edits, date moves, voids, merges, splits, closes and undos, is never reused, is owned by one slot for ever, and the register explains every retired number.
- [x] From any old entry the document, the reason for the change and all current entries can be found.
- [x] The independent verifier replays reversals, links and number assignments/retirements from the log and refuses each kind of tampering in the R4a row.
- [x] The code paths the plan retires are gone, and the R4a row's required tests hold, each with a test.
- [x] With the gate off nothing changes.
