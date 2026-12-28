---
created: 2026-12-11
updated: 2026-12-28
type: feature
status: open
priority: normal
labels: [vat]
related: ['@open-items-model']
blocked_by: ['@open-items-model']
lane: open-items
---

# Support payment-basis VAT (maksuperusteinen ALV) as a separate feature

## Description

A company whose calendar-year turnover is at most 500 000 euros may report
VAT on a payment basis: sales VAT falls due in the month the customer pays,
and input VAT is deducted in the month the company pays, instead of on
delivery or invoicing (AVL 137 and 143 §;
[Verohallinto](https://www.vero.fi/yritykset-ja-yhteisot/verot-ja-maksut/arvonlisaverotus/pienyrityksen-maksuperusteinen-alv/)).
aggountant does not support this today: the VAT computation assigns tax to
periods by delivery or invoice date only (`crates/domain/src/vat/`). The VAT
return itself needs no new field: the return's payment-basis marker (data
item 337) was removed from periods starting 1/2025, so a payment-basis return
looks like any other. `file-vat` only reads `VATOnCashBasis` from a filed
return and treats a non-empty, non-false value as a difference
(`crates/broker/src/vero_vat_api.rs`).

Payment-basis VAT is a feature of its own, not part of the first open-items
slice (`open-items-model`, ADR-12). It depends on that model, because every
incoming payment must be matched to an invoice to compute its VAT share.

## What it requires (to be confirmed by research)

- Each payment matched to an invoice; the VAT share comes from the invoice's
  VAT breakdown, pro rata for partial payments.
- Tracking of unpaid sales invoices: VAT falls due at the latest 12 months
  after delivery even if unpaid.
- Exceptions that stay on accrual basis: imports, exports, intra-EU supplies
  and acquisitions, reverse-charge cross-border services.
- Switching into and out of the method, and the VAT of unpaid invoices at
  the switch.
- Whether a settlement link that changes a filed VAT figure must enter the
  sealed hash chain or the period lock (ADR-12, open question on links
  outside the chain).

## Open questions

- How common is the method among small Finnish companies, and should it be a
  per-company setting from onboarding?
- Credit losses and credit notes under payment basis.
- How the open-items model must store invoice VAT breakdowns and delivery
  dates so that this feature can be added without a data-copying migration.

## Acceptance Criteria

- [ ] Research on the domain and its requirements is complete and reviewed.
- [ ] Decision recorded on scope and on how it builds on the open-items model.
