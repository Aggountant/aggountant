---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: in-progress
priority: high
epic: editable-vouchers
preparation: ready
lane: voucher-model
lane_seq: 85
collision: [crates/ledger]
---

# Convert the voucher journal to reversals and reserved numbers (R4a)

## Description

Slice R4a of `issues/editable-vouchers/plan.md`: convert the landed slices R1-R4 to the rewritten plan before R5 builds on them. They store an edit as a new content version under the same ID and assign numbers only at close. The plan now reverses the old entry and posts the new one in one changeset, and a voucher holds its number from posting on.

## Acceptance criteria

- [ ] Editing, splitting, merging, voiding, undo and bank dismissal reverse every retired entry exactly once and post every result as a fresh entry; the whole changeset is stored or nothing is.
- [ ] A reversal cancels every account and VAT field of its target to the cent for every posting shape, and a reader that adds all signed rows gets the live totals.
- [ ] A number is reserved at posting, survives edits, other vouchers' changes and any closing order, is never held by two live vouchers, and never moves once locked by a citation or a close.
- [ ] From any old entry the document, the reason for the change and all current entries can be found.
- [ ] The independent verifier replays reversals, links, reservations, releases and locks from the log and refuses each kind of tampering in the R4a row.
- [ ] The code paths the plan retires are gone, and the R4a row's required tests hold, each with a test.
- [ ] With the gate off nothing changes.
