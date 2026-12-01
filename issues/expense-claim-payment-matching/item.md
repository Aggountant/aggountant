---
created: 2026-11-24
updated: 2026-12-01
type: feature
status: open
priority: normal
provenance: other
provenance_detail: technical-decision slice of ADR-11
source_ref: taskfleet:01m87gzzt5thzm0qb8xrqabanq/slice:expense-claim-payment-matching
originating_run: 01m87gzzt5thzm0qb8xrqabanq
originating_run_kind: technical-decision
lane: expense-claim
lane_seq: 40
collision: [crates/import]
blocked_by: ['@expense-claim-approve-seal']
---

# Match expense claim payments in bank import and record other settlements

## Description

## Goal

When the bank statement shows the payment to the claimant, the import books
it as the settlement of the named claims, so the claim knows it is paid and
the Incomes Register payment date is a fact from the bank. Follows ADR-11
(`docs/site/adr-11-expense-claim.md`, section 6); this issue owns the
settlement details. aggountant pays nothing and keeps no payables ledger
(`crates/AGENTS.md`, "Vouchers, not ledgers of receivables"): the amount
outstanding is derived from links between vouchers.

## Scope

- `import camt` resolution kind "settles claims C1, C2": seals the payment
  voucher (claimant payable to bank) and writes the settlement link in the
  same batch transaction. The named claims' outstanding amounts (derived
  from links) must equal the payment; partial payment refuses for now.
  Partial settlement (offset plus bank payment of one claim) comes later
  with the travel-advance slice after the first version (ADR-11 section 11),
  so the settlement link should not assume one settling voucher per claim.
- `claim settle` for a payment made otherwise (offset against a receivable
  from the claimant, an account whose statement is not imported): seals the
  settling voucher with evidence. The offset date is the Incomes Register
  payment date (product owner 2026-11-26, ADR-11 section 6; Tax
  Administration VH/5655/05.00.00/2026, ch. 2.1). When the offset and the
  bank payment of the difference would fall in different months the source
  does not settle the date; the guidance is to date the offset on the day
  the difference is paid.
- A claim payment never also matches as an ordinary bank entry
  (`BANK_ENTRY_POSSIBLY_BOOKED` rules unchanged).

## Acceptance criteria

- [ ] A synthetic statement paying two claims in one transfer settles both; a wrong sum refuses the batch.
- [ ] Re-importing an overlapping statement does not settle twice.
- [ ] Outstanding per claim is correct with a shared payable account.
- [ ] User guide (fi/en) bank-import page covers claim payments.

## Likely files

`crates/cli/src/bank_import.rs`, `crates/ledger/src/bank_event.rs`,
`crates/ledger/src/expense_claim.rs`, `crates/ledger/src/store/sqlite_fiscal.rs`,
`crates/cli/src/claim.rs`, `docs/user/{fi,en}/tasks/import-bank-statement.md`.

## Dependencies

Needs `expense-claim-approve-seal`.

## Decision

ADR-11, `docs/site/adr-11-expense-claim.md` (Accepted 2026-11-26); decision issue `expense-claim-model`. The ADR states the principle; the details above are this issue's own. Dependencies above are prose; the conductor sets `blocked_by` after triage.

## Comments

### 2026-11-28T06:23:57Z · @worker

ADR-12 (`docs/site/adr-12-open-items.md`, Proposed 2026-11-28) changes this slice as follows:
- The settlement link is the generic item-settlement row created by `expense-claim-approve-seal` (one row per settling posting and item, with the allocated amount, kind and evidence), not a claim-specific link. `claim settle` writes the same rows; an offset voucher writes two (the claim through its payable posting, a receivable item through its receivable posting).
- Double payment is refused inside the import's write transaction: outstanding is recomputed under the writer lock before the link is written; a settlement of an item with nothing outstanding or above it refuses the batch (rejection log), naming every live settlement of the item (voucher number, date, amount, bank reference) and the next step (book the transaction as a receivable from the payee).
- Re-import with the same settlement is an observation; a different settlement stops the batch (link changes go through `open-item-link-correction`).
- `claim settle` while a payment schedule is live succeeds with a warning that the bank will still pay unless the schedule is cancelled there.
- ADR-12 open questions 5–7 land here once answered: partial payment refused with guidance (paid part as a `claimant_receivable` item naming the claim, offset later; the claim's status and pay-now amount net of open receivables naming it); a second payment as a `claimant_receivable` item and an "overpaid" claim state; and whether the import stops on an ordinary posting that reduces the claims payable while a matching claim is open.
- Companies without claims: the import checks one indexed existence query and otherwise behaves byte-identically (regression test).

### 2026-12-01T21:05:36Z · @worker

ADR-12 was rewritten on 2026-12-01 as the general open-item model. The note of 2026-11-28 stands with new numbering: partial payment is open question 2, overpayment question 3, and stopping the import on an unlinked posting question 4. The receivable from the claimant is an item of the general kind advance naming the claim (earlier `claimant_receivable`).
