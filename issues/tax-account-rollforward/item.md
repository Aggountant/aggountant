---
created: 2026-11-11
updated: 2026-12-01
type: feature
reporter: jari
status: open
priority: normal
preparation: ready
lane: tax-account
lane_seq: 1
collision: [crates/ledger, crates/process]
---

# Track the tax account: liabilities, payments and interest

## Description

The Tax Administration's tax account holds VAT liabilities and refunds,
payments, late-payment interest and possibly a payment plan. The general
ledger balance alone does not say what is on the tax account, and reconciling
the two is manual today.

Record tax-account events (liability, payment, interest) with source and
as-of identity, linked to ledger vouchers and artifacts, and show the
difference between the derived balance and the authority's balance. A full
payment-plan model and live synchronisation are left out.

## Acceptance Criteria

- [ ] Tax-account events can be recorded and listed with their source.
- [ ] A report shows derived vs authority balance and the difference.

## Comments

### 2026-11-28T06:23:57Z · @worker

ADR-12 (`docs/site/adr-12-open-items.md`, Proposed 2026-11-28) reserves the open-item kind `tax` in the generic tables. When this issue models tax-account liabilities and payments, coordinate so a declared tax is an open item settled through the same settlement link, rather than a second list of what is owed. `camt-creditor-reference` already recognises an outgoing payment with the company's self-assessed tax reference.

### 2026-12-01T21:05:36Z · @worker

ADR-12 was rewritten on 2026-12-01 as the general open-item model. The note of 2026-11-28 is kept and corrected: tax is no longer a reserved name but one of the kinds the product owner decided on 2026-12-01, so a declared tax is an open item in the same list (ADR-12 sections 1 and 10, fourth in the order of implementation). This issue builds that kind and adds what items cannot show: the authority's balance, interest and refunds used. A scheduled tax payment is the same fact as for any payable (section 5). A self-assessed tax reference recognises a tax payment but not its period, so which tax item a payment settles is a proposal to approve (section 7).
