# Assessment of the imported-bank-account-mark-never-clears review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Test did not show the approval binds the list | CONFIRMED | LIKELY | BETTER | NONE | HIGH | FIX, applied |
| F2 | List accepted unchecked | CONFIRMED | RARE | NEUTRAL | NONE | HIGH | FIX in part, applied |
| F3 | Error-code tables opened with 1730 | CONFIRMED | LIKELY | BETTER | NONE | HIGH | FIX, applied |
| F4 | Input help lacked the confirmation guard | CONFIRMED | LIKELY | BETTER | NONE | HIGH | FIX, applied |

FIX: 4   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: the test now previews with the list, shows that a seal approved with
  that hash refuses a different list (`IMPORT_PREPARATION_CHANGED`), and then
  seals with the approved one.
- F2: `check_bookings` refuses the entry's own `bank_account` and a repeated
  account (`INVALID_ASSIGNMENT`), tested for the own-account case. An account
  that is not marked stays accepted, as the plan decides: it changes nothing
  and the approval still binds it. An account missing from the chart is not
  checked here, because `import` does not read the chart; a contra posting on
  such an account is already refused when the voucher is built.
- F3 and F4 are wording fixes.

No finding remains open.

## Simplicity

- **Reused.** The existing early-conflict path, the `BankEventBooking::New`
  shape, the preparation-hash framing and `check_bookings`. No new error code,
  store, command or masterdata.
- **Repetition.** The field takes the same three hops as `not_booked_by`
  (`Assignment`, `BankEventBooking::New`, `PreparedEntryBinding`); the Ledger
  cannot depend on `import`, so the copy follows the layering.
- **Left out on purpose.** Clearing the mark automatically from correction
  vouchers (no machine-readable link to the corrected voucher, so it would
  be a guess; recorded in `crates/ledger/AGENTS.md`), and a durable
  per-account record (a store change out of proportion for a rare mistake).
