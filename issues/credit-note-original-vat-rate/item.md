---
created: 2026-12-15
updated: 2026-12-15
type: bug
status: open
priority: normal
related: ['@vat-negative-period-filing']
---

# A credit note's VAT may use the credit note's date rate instead of the original supply's rate

## Description

The Tax Administration applies the original supply's VAT rate to a credit
note or other adjustment of that supply. Reading the code suggests aggountant
resolves a credit note's rate from the credit note's own document date
(`resolve_vat_rate` receives `document_date`), so a credit note issued after a
rate change would be computed at the new rate. Not yet confirmed by running
the product.

## Example (synthetic)

A December 2025 sale at 14 % (base 1 000.00, VAT 140.00) is credited in full
in January 2026, when the rate is 13.5 %. The correct reduction is 140.00;
the date rate gives 135.00, and the January return is 5.00 too high.

## Acceptance Criteria

- [ ] Confirm the behaviour with a test across a rate change.
- [ ] If confirmed, a credit note referring to an earlier supply uses that
      supply's rate, or the user states the rate explicitly.
- [ ] Assess whether any filed period could be affected (credit notes across
      the 1.9.2024 and 1.1.2026 rate changes).

Found while researching negative VAT periods (dev research
`alv-negatiivinen-kausi`, example 4).
