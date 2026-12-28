---
created: 2026-12-28
updated: 2026-12-28
type: bug
status: fixed
priority: high
epic: editable-vouchers
preparation: ready
lane: voucher-model
lane_seq: 95
collision: [crates/ledger]
closed: 2026-12-28
closed_by: agent
---

# Change vouchers that a receipt run produced (R5a)

## Description

Slice R5a of `issues/editable-vouchers/plan.md`. `voucher-process-references` (R5) refuses every change to a voucher that a run produced, also after the run has completed, and to every voucher with an open obligation or a matched receipt. Almost every voucher in a real home comes from a captured receipt or a matched bank entry, so the feature could not correct a wrong account or VAT treatment, or void a duplicate invoice, which is what it exists for.

The plan protects less: pending effects until recovery is done, matched receipts and outstanding obligations from **removal** or a **period move**, and it asks for an explicit, validated transfer of the dependency when an entry is replaced. Only corrections, payroll, attributed entries and year-close output are closed to generic change.

## Acceptance criteria

- [x] A completed run does not protect the voucher it produced. A pending effect still does, and the refusal names the run to resume.
- [x] An edit of a captured or matched voucher (account, VAT, description, split of the amount over accounts) is allowed in an open period. Its obligation, matched receipt, attachment, bank link and natural key follow to the new entry in the same changeset.
- [x] On a split the dependencies follow the part the request names; on a merge they are joined on the survivor, and a merge that would join two different receipts or obligations into something untrue is refused by name.
- [x] Changing the amount or the counterparty of a voucher with an open obligation is refused unless the request states what happens to the obligation: it follows with the new amount, or it is settled. Nothing about a debt changes silently.
- [x] A duplicate can be voided in one request: the request says that the obligation ends with the voucher and that the receipt returns to the unmatched ones or is discarded, with the reason. Without that the void is refused, and the message says what to add.
- [x] A move to another period while an obligation is open is refused as the plan says.
- [x] Undo restores entries and dependencies together, also after a transfer and after a void that ended an obligation. A payment or a filing recorded meanwhile refuses the undo.
- [x] Payroll, attributed, correction and year-close vouchers stay protected as they are.
- [x] The process files (runs, intake, obligations) and the journal never disagree after a crash at any point of the above; resume converges without posting again.
- [x] The independent verifier replays every transfer, release and restoration and refuses a dependency that points to a retired entry, vanished without a reason or was transferred to an entry of another document.
- [x] End-to-end tests on a journal home: capture a receipt with the wrong account and correct it; capture the same invoice twice and void one; match a receipt to a bank entry and change its VAT treatment; pay the obligation after an edit.
- [x] With the gate off nothing changes.

## Resolution

### 2026-12-28T15:46:32Z · @agent

R5a implemented in full: completed process effects no longer protect, transfer/settle/unmatch/discard dispositions move obligations and matched receipts through edit/split/merge/void/override, undo and independent verifier replay cover transfer/release/restore, process files reconcile from the journal, E2E tests and full local CI green, focused Astra and independent Opus reviews fixed.
