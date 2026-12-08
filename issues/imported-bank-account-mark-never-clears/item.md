---
created: 2026-12-06
updated: 2026-12-08
type: bug
status: fixed
priority: normal
related: ['@camt-transfer-between-imported-accounts']
closed: 2026-12-08
---

# An account stays an imported bank account after a mistaken import is corrected

_Source: review of pull request 17, 2026-12-06_

## Description

`candidate_vouchers` in `crates/ledger/src/bank_event.rs` marks an account as an imported bank account for every voucher sealed under the import prefix whose bank leg is on it. A voucher that was later corrected still counts, so the mark never clears.

If a statement is once imported with the wrong `bank_account` (for example a clearing account such as 1730), every later entry with a contra leg on that account is refused with `CONTRA_IS_IMPORTED_BANK_ACCOUNT`. The refusal has no override: `imported_account_contras` does not read `not_booked_by`, which is the way out of `BANK_ENTRY_POSSIBLY_BOOKED`. The error message advises routing the transfer through 1730, which is the refused route when 1730 is the mistaken account.

Found by reading the code; not reproduced. Nothing is sealed wrongly: the failure is a refusal, and the user can route the transfer through another clearing account. The guide does not say so.

Options: ignore vouchers that a correction has reversed when building the set of imported accounts; give the refusal an explicit override; or document the way out in the bank-import guide pages and stop naming a fixed account in the message when that account is the refused one.
