---
created: 2026-12-15
updated: 2026-12-15
type: bug
status: open
priority: normal
related: ['@vat-negative-period-filing']
---

# Month close accepts a period whose VAT return cannot be computed

## Description

A month whose credit notes exceed its sales gives a negative sales-VAT
total. `file-vat preview` then fails with `VAT_CURRENCY: sales_vat and
purchase_vat must be non-negative totals` (`crates/domain/src/vat/filing.rs`),
which `vat-negative-period-filing` tracks. The month close does not notice:
it accepts the period and its gate says "the period's VAT return is made from
these figures" (`crates/process/src/close_period.rs`). The user learns that
the return cannot be made only when filing.

## Reproduction (synthetic)

1. In an otherwise empty month, book one credit note for an earlier sales
   invoice (debit sales VAT 102.00) and no sales.
2. Close the month: accepted, no warning.
3. Run `file-vat preview` for the month: `VAT_CURRENCY` error.

## Expected

The close either stops or states that the period's VAT return cannot be
computed, naming `vat-negative-period-filing`.

## Acceptance Criteria

- [ ] Closing a period whose VAT return cannot be computed stops or warns
      with the reason.
- [ ] A test covers a month with only a credit note.

Found by running the product on invented company data (commit `37417f5`).
