# Assessment of the camt-transfer-between-imported-accounts review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Direct transfer to an imported liability account still sealed | CONFIRMED | RARE | NEUTRAL | MINOR | HIGH | FIX (data integrity), applied |
| F2 | A wrong `bank_account` on one entry marks that account as imported | CONFIRMED | PLAUSIBLE | NEUTRAL | MINOR | HIGH | FIX, applied |
| F3 | Guide and skill said 1730 nets to zero | CONFIRMED | LIKELY | BETTER | NONE | HIGH | FIX, applied |
| F4 | Schema plan misdescribed the candidate search | CONFIRMED | LIKELY | BETTER | NONE | HIGH | FIX, applied |

FIX: 4   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1 needs a camt-fed account on a liability account and one particular
  order of booking. That is rare, but the result is money booked twice, so
  it is fixed: data integrity is not filtered out. The cost is that a hand
  voucher under the `bank-import:` prefix could mark a liability account. No
  such producer exists.
- F2 is the likelier slip, since one entry of a statement can be given the
  wrong account. A statement is one bank account, so mixed accounts in one
  input were always a booking error. Refusing them (`INVALID_ASSIGNMENT`) is
  also what makes "fed by camt import" reliable. This changes behaviour for
  input that was accepted before, and the CHANGELOG says so.
- F3 and F4 are wording fixes.

No confirmed finding remains open. The residuals (a transfer before the
second account's first import, other currencies, the unreserved prefix) are
described in `review.md`. None of them is a filing-worthy defect on its own.
Letting one voucher stand for both legs is
`bank-event-several-per-voucher`.

## Simplicity

- **Reused.** The existing early-conflict path in `resolve_bank_batch`: the
  new refusal is one more `BankEventConflictCode`, so preview and seal refuse
  alike, and a refused seal is audited. Also reused: the single per-batch
  read of every voucher that the candidate search already did (now one pass
  builds both the candidate list and the imported-account map), the
  existing `not_booked_by` and correction-voucher route as the way out, and
  `check_bookings` for the one-account rule.
- **Repetition.** The bank-leg shape is stated in the import's projection
  and read back in the Ledger. The Ledger cannot depend on `import`, and no
  stored field carries the account, so the reading stays. A test in
  `crates/import/tests/parse.rs` pins the shape, and `crates/ledger/AGENTS.md`
  names that test.
- **Left out on purpose.** No stored IBAN-to-account table (that would be a
  migration). No new chart edition: 1730 is used, and the dedicated account
  is `chart-dedicated-transfer-account`. No binding of several events to one
  voucher (see `schema-plan.md`).
