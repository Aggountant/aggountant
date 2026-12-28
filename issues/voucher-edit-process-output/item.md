---
created: 2026-12-28
updated: 2026-12-28
type: bug
status: in-progress
priority: high
epic: editable-vouchers
preparation: ready
lane: voucher-model
lane_seq: 95
collision: [crates/ledger]
---

# Change vouchers that a receipt run produced (R5a)

## Description

Slice R5a of `issues/editable-vouchers/plan.md`. `voucher-process-references` (R5) refuses every change to a voucher that a run produced, also after the run has completed, and to every voucher with an open obligation or a matched receipt. Almost every voucher in a real home comes from a captured receipt or a matched bank entry, so the feature could not correct a wrong account or VAT treatment, or void a duplicate invoice, which is what it exists for.

The plan protects less: pending effects until recovery is done, matched receipts and outstanding obligations from **removal** or a **period move**, and it asks for an explicit, validated transfer of the dependency when an entry is replaced. Only corrections, payroll, attributed entries and year-close output are closed to generic change.

## Acceptance criteria

- [ ] A completed run does not protect the voucher it produced. A pending effect still does, and the refusal names the run to resume.
- [ ] An edit of a captured or matched voucher (account, VAT, description, split of the amount over accounts) is allowed in an open period. Its obligation, matched receipt, attachment, bank link and natural key follow to the new entry in the same changeset.
- [ ] On a split the dependencies follow the part the request names; on a merge they are joined on the survivor, and a merge that would join two different receipts or obligations into something untrue is refused by name.
- [ ] Changing the amount or the counterparty of a voucher with an open obligation is refused unless the request states what happens to the obligation: it follows with the new amount, or it is settled. Nothing about a debt changes silently.
- [ ] A duplicate can be voided in one request: the request says that the obligation ends with the voucher and that the receipt returns to the unmatched ones or is discarded, with the reason. Without that the void is refused, and the message says what to add.
- [ ] A move to another period while an obligation is open is refused as the plan says.
- [ ] Undo restores entries and dependencies together, also after a transfer and after a void that ended an obligation. A payment or a filing recorded meanwhile refuses the undo.
- [ ] Payroll, attributed, correction and year-close vouchers stay protected as they are.
- [ ] The process files (runs, intake, obligations) and the journal never disagree after a crash at any point of the above; resume converges without posting again.
- [ ] The independent verifier replays every transfer, release and restoration and refuses a dependency that points to a retired entry, vanished without a reason or was transferred to an entry of another document.
- [ ] End-to-end tests on a journal home: capture a receipt with the wrong account and correct it; capture the same invoice twice and void one; match a receipt to a bank entry and change its VAT treatment; pay the obligation after an edit.
- [ ] With the gate off nothing changes.
