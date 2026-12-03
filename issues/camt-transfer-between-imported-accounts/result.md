# Result: camt-transfer-between-imported-accounts

## Narrow fix (built)

`import camt seal`, preview and seal alike, refuses a new voucher whose
contra posting is on another bank account fed by camt import
(`CONTRA_IS_IMPORTED_BANK_ACCOUNT`). It is an early conflict in the Ledger's
batch resolution (`crates/ledger/src/bank_event.rs`), so the whole statement
stops before anything is written, and a refused seal leaves a rejection
record. The message says what happened and how to fix it: book the transfer
through a clearing account.

**How "fed by camt import" is decided.** Nothing records which ledger
account a statement's IBAN is kept on, so it is read from the vouchers the
import has already sealed. An account is a bank account fed by camt import
when a voucher sealed under the import's natural-key prefix (`bank-import:`)
has its bank leg on that account. The bank leg is read from the voucher's
shape (`imported_bank_leg`):

- with a VAT treatment, the expansion's `contra_account`, which the import
  always sets to the assignment's `bank_account`;
- otherwise the first posting, provided every other posting is on the
  opposite side (the import's plain projection writes the bank leg first).

The reading is believed only on an asset or liability account. A test in
`crates/import/tests/parse.rs` pins both shapes. The entry's own bank
account is never treated as a contra. A company that imports one account
therefore sees no change. Vouchers bound through `existing_vouchers` keep
their own natural key and do not mark an account. A statement's assignments
and bindings must all name the same `bank_account`, so one mistyped entry
cannot mark another account.

Both checks run only for entries not yet booked. Already sealed vouchers are
untouched, and a re-export of an earlier direct transfer is still a
duplicate observation.

**The other order.** If the first leg was booked directly before the second
account's statements were imported, the contra check could not see it. The
candidate search now also covers import vouchers of other bank accounts. One
that posts the entry's amount on the entry's side of the entry's bank
account within 7 days stops the import with `BANK_ENTRY_POSSIBLY_BOOKED`.
Such a voucher cannot be bound, so the message gives the way out: move its
leg to the clearing account with a correction voucher, assign the entry
against the clearing account, and list the voucher in `not_booked_by`.

**Clearing account.** The bundled chart has no transfer account. The
conductor decided to use `1730 Muut lyhytaikaiset saamiset` and to file
`chart-dedicated-transfer-account` for a dedicated account. The
capture-receipt skill steers own-account transfers through 1730 and asks,
at the first transfer, whether the other account's statements are imported
too, because the program can refuse only after that account's first import.
The fi/en bank-import guide pages, the error-code tables and `status.md`
describe the route.

**Tests.** `crates/cli/tests/import_camt.rs` covers Esimerkki Oy with 1910
and 1920 both imported and a 500.00 transfer. The direct contra is refused
in preview and seal from either statement. The 1730 route seals each leg
once and 1730 nets to zero. A direct transfer sealed before 1920 was
imported stops the 1920 import, the correction plus `not_booked_by` route
seals, and the re-export stays a duplicate. Also tested: a liability-kept
imported account, and the refusal of mixed `bank_account` values.

## Design (not built)

`schema-plan.md`: record which posting each bank transaction stands for
(`bank_event_posting`, unique per posting instead of per voucher), a one-way
v10 table rebuild with lazy backfill, and how it relates to ADR-12. Both
need the same posting address, but they are separate relations, and neither
should wait for or be part of the other. The decision is
`bank-event-several-per-voucher` (untriaged). The plan recommends waiting
for a real case.

## Review

`review.md` and `assessment.md`: four confirmed findings (a liability-kept
bank account, a per-entry `bank_account` slip, the 1730 wording, the plan's
wording), all fixed.
