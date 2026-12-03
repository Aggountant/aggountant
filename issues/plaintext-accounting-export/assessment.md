# Assessment of the plaintext-accounting-export review

Assessed against the slice's final diff (the fix is in the same commit).

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | A later foreign-currency voucher blocked an earlier range | CONFIRMED | RARE | NEUTRAL | NONE | HIGH | FIX — applied |
| F2 | Export migrates an older home on open | INCORRECT (as a defect of this change) | OCCASIONAL | NEUTRAL | MAJOR | HIGH | DROP (1b: same behaviour as every read command; by design) |

FIX: 1   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 1

- F1: reproduced with a USD voucher sealed after the range. Non-EUR vouchers
  are rare in these books, but the cost was a refused export for an
  unrelated reason. Fixed by skipping later vouchers first; the refusal for
  an in-range non-EUR voucher now carries the statements' `STATEMENTS` code.
  Tested.
- F2: the facts are right (open-time migration exists), the conclusion is
  not: a non-migrating read path would be a change to every command's store
  opening, not to this slice, and on a current home the export is tested to
  leave every byte unchanged.

No data-integrity finding remains open. No follow-up issue was filed.

## Simplicity

- Reused: `fiscal_year_data` for the opening balance and the statement-year
  voucher set (the same projection `report statements` folds, so the two
  cannot disagree on which vouchers count or on which date); `verify` for the
  chain gate and head; `decode_view` for each exported voucher's hash and
  original body; `write_new` and the stdout/`content` convention of
  `report statements`; the existing `PERIOD_NOT_SEALED` explanation, now
  parameterised by command (`opening_not_sealed(what, …)`) instead of copied.
- Repetition: the in-range/opening partition is new arithmetic, but it is a
  plain per-account sum of the same signed amounts the statements sum; no
  KPA mapping or statement row logic is restated.
- Left out on purpose: Beancount (the `JournalFormat` enum is the seam;
  nothing else is built), multi-year exports (each year has its own opening
  balance), a non-migrating open path, company name or software version in
  the header (the text would stop being a pure function of the sealed
  books).
