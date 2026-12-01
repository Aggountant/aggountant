---
created: 2026-11-28
updated: 2026-12-01
type: task
status: open
priority: high
lane: open-items
lane_seq: 10
---

# Decide the open-item model (expense claims first, then sales and purchase invoices)

## Goal

Decide how aggountant knows, between period closes, what is still open: an
approved expense claim not yet paid (or scheduled for payment), and later
issued sales invoices and purchase invoices not yet settled. Record it as an
ADR and split the implementation into slices.

## Why now

A production deployment reported that sales invoices and expense-claim
payments are created in the bank's own invoicing tool, so the books learn
about them only at period close from the statement. An approved claim whose
payment was scheduled mid-month looked unpaid at month close and was nearly
paid twice. Bank statements carry only booked transactions, so a scheduled
payment never appears there.

`expense-claim-approve-seal` makes the expense claim's only allowed fiscal
store migration. If its settlement link is claim-specific, generalising it
later needs a second, data-copying migration over production homes. The
decision must therefore land before that slice starts.

## Constraints

- `crates/AGENTS.md`, "Vouchers, not ledgers of receivables": no invoicing,
  receivables ledger, collection or payment batches. The ADR decides whether a
  derived open-item view fits that rule and proposes its wording.
- Companies that do not use the feature see no questions, changes or slowdown.
- aggountant never initiates payments.

## Done

ADR accepted by the product owner; slices filed; `expense-claim-approve-seal`
updated to create the generic tables if the ADR so decides.

## Comments

### 2026-11-28T06:23:57Z · @worker

ADR written: `docs/site/adr-12-open-items.md` (Proposed), with companions `adr-12-open-items-kirjanpitajalle` and `adr-12-open-items-arkkitehdille`. Review and assessment beside this issue (`review.md`, `assessment.md`). New slices filed unlaned: `expense-claim-payment-schedule`, `open-item-link-correction`, `invoice-open-items`, `open-item-reference-matching`, `close-open-item-balance-check`; notes added to `expense-claim-approve-seal` (exact migration contents), `expense-claim-payment-matching`, `expense-claim-status`, `expense-claim-correction`, `expense-claim-legacy-migration`, `expense-claim-external-import`, `month-batch-approval`, `tax-account-rollforward`. This issue stays open until the product owner accepts the ADR; its eight open questions are in the ADR's "Open questions" section.

### 2026-12-01T21:18:45Z · @worker

ADR-12 rewritten as the general open-item model after the product owner's decision of 2026-12-01 (`docs/site/adr-12-open-items.md`, still Proposed, with both companions). What changed: the ADR now decides the concept for every kind (expense claim, sales invoice, purchase invoice, tax, advance) instead of claims with invoices deferred; it adds how an invoice made in another system becomes an open item, the scheduled-payment fact for any payable, reference proposals in the bank import, what the weekly view and the close show, and the order of implementation by kind. Table columns, codes and command names moved out of the ADR into the slice issues. The eight open questions are now: the rule's wording, partial payments, overpayment, an unlinked posting in the import, a stale schedule, evidence for a schedule, the primary weekly view of open sales invoices, and when a sales invoice is booked. Issues: `invoice-open-items`, `open-item-reference-matching` and `close-open-item-balance-check` say they are part of this decision and no longer wait for a separate one; `expense-claim-payment-schedule` is retitled (the fact is general, claims use it first; the slug is kept) and now owns the question whether claim warnings belong to the close's approved content; notes on `month-batch-approval` (settlement-proposal part withdrawn) and `tax-account-rollforward` (kept, corrected) and renumbering notes on four claim issues. Second review and assessment: `review-2026-12-01.md` and `assessment-2026-12-01.md` beside this issue; three fixes applied (stale schedule on a partly settled item, KPL 2:4's supervision condition, the claims-account balance check moved into the first step) and one uncertainty carried in open question 2. This issue stays open until the product owner accepts the ADR.

## Decisions

### 2026-12-01T20:59:33Z · @conductor

Product owner 2026-12-01: the open item is a general concept, any receivable or payable that arises from a sealed posting and is settled by a link (sales invoice, purchase invoice, expense claim, tax, advance). The expense claim is only the first kind to use it. ADR-12 is rewritten as the general model; sales and purchase invoices are part of this decision, not deferred to a separate one.
