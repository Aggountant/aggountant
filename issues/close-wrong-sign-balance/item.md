---
created: 2026-12-15
updated: 2026-12-15
type: bug
status: fixed
priority: normal
related: ['@contra-accounts-fiscal-periods', '@close-open-item-balance-check']
closed: 2026-12-15
---

# Close and year-end gate accept a receivable or payable account with the wrong sign

## Description

A purchase invoice paid twice leaves the accounts-payable account (2700) with
a debit balance, which is a receivable from the supplier. The month close and
the year-end `ApproveTaseErittelyt` gate both show the negative balance
without a warning, and the balance sheet nets it into "Lyhytaikainen vieras
pääoma". The same happens with a credit balance on trade receivables (1700).
The check needs no open items: the chart already knows each account's
normal side.

## Reproduction (synthetic)

1. Book a purchase invoice of 627.50 (credit 2700).
2. Import a statement that pays it twice (debit 2700 twice).
3. Close the month and start `close-year`: 2700 shows -627.50 and no step
   warns.

## Expected

The close and the year-end gate warn when a receivable or payable account
has the opposite of its normal sign, and the statements present such a
balance on the side it belongs to.

## Related

`contra-accounts-fiscal-periods` (normal sign in the chart),
`close-open-item-balance-check` (needs open items; this does not).

## Acceptance Criteria

- [x] Month close and year-end gate warn on a wrong-sign balance on
      receivable and payable accounts.
- [x] A test covers a purchase invoice paid twice.

Found by running the product on invented company data (commit `37417f5`).

## Resolution

### 2026-12-15T12:12:19Z · @issuectl

Period close and the year-end balance-specification gate warn without blocking approval. How to present genuine opposite-side balances in the financial statements is left for later, as recorded in result.md.
