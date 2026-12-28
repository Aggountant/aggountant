---
created: 2026-12-28
updated: 2026-12-28
type: feature
status: done
priority: high
epic: editable-vouchers
preparation: ready
lane: voucher-model
lane_seq: 100
collision: [crates/cli]
closed: 2026-12-28
closed_by: agent
---

# Commands to change vouchers, on a trial home (R7)

## Description

Slice R7 of `issues/editable-vouchers/plan.md`, moved before R6 so that people can try the model before it is decided on. The ledger can change, split, merge, void and undo vouchers, but only tests can reach it. This slice gives a person and their agent the commands, on a **trial home** only.

## Acceptance criteria

- [x] `init` can create a trial home that uses the voucher journal. The choice is explicit, is written into the home, and every command that writes to it says that it is a trial. No option converts an existing home, and a home that was not created as a trial cannot be opened as one. The normal `init` and all existing homes behave as before.
- [x] In a trial home the ordinary work runs: posting, capturing a receipt, matching receipts, importing a bank statement, obligations, `payroll compute` with its vouchers, closing a month, VAT preview, monthly report, the year-end dry run. What does not work yet is refused by name; nothing is sent to an authority from a trial home.
- [x] Commands to change a voucher (content, account, VAT, date), split it, merge several, void it, undo a whole change, rebook a voided part and attach later evidence. Each takes the voucher by its number or ID for reading, and the exact version for writing, so that a change based on an old view is refused with what is current.
- [x] Every change has a dry run that shows before and after, the effect on the VAT return and result of the month, and what must be stated about an obligation or a matched receipt. The apply repeats the check and refuses if something moved meanwhile.
- [x] Commands to read: the history of a voucher (who, when, why, what before), the list of changes, one change, and the number register with the reason for each retired number.
- [x] Refusals name the reason and the way forward, with stable codes in the error catalogue. `--json` output and exit codes follow the program's conventions, and a repeated request returns the first result.
- [x] Random sequences of commands on the built binary keep the plan's invariants: every invoice that was not voided is in the books exactly once, the sum of all entries equals the daybook, numbers never change or repeat.
- [x] A practice script builds a trial home with a realistic month for Esimerkki Oy and goes through: wrong account, wrong VAT, a duplicate invoice, a payroll summary split by person, two vouchers merged, undo of each, and a closed month that refuses. Its transcript reads as documentation.
- [x] A guide page in both languages, clearly marked as a trial, and a skill text that tells an agent how to make a change for its user: look, dry run, say what changes, ask when a debt or filed VAT is touched, apply.
- [x] Without a trial home nothing changes.

## Resolution

### 2026-12-28T16:54:31Z · @agent

Implemented R7 on explicit trial homes only: init --trial marker, trial-aware CLI opens and authority refusals, voucher change (edit/split/merge/void/undo/rebook/evidence) with state-bound dry-run/apply, history/changes/numbers reads, report/export number bridge, trial guide and change-voucher skill, trial practice script and built-binary randomized integration tests. Both required model reviews were assessed and their confirmed findings fixed; full ci-local gate and practice scripts passed.
