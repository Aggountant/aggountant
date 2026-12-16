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

The close and the year-end gate show the affected accounts and refuse
approval until the opposite-side balances are resolved. The operator can
reclassify a genuine overpayment instead of changing the original voucher.

## Related

`contra-accounts-fiscal-periods` (normal sign in the chart),
`close-open-item-balance-check` (needs open items; this does not).

## Acceptance Criteria

- [x] Month close and the year-end balance-specification gate show wrong-sign
      receivable and payable balances and refuse approval.
- [x] Tests cover a purchase invoice paid twice and approval after reclassification.

Found by running the product on invented company data (commit `37417f5`).

## Resolution

### 2026-12-15T12:12:19Z · @issuectl

Period close and `ApproveTaseErittelyt` show the affected accounts and refuse approval with `CLOSE_WRONG_SIGN_BALANCE`. Reclassify the balance with a new entry. The check itself does not move balances or change statement layout.
