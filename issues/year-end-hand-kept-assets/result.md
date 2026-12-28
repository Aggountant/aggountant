# Result: year-end-hand-kept-assets

The proposal in `666b0d9` was kept and completed. An asset in `close-year start`
may give `book_value_end` and leave `asset_class` out; the register closes it at
that value without a class, the run computes nothing for it, and the unchanged
register comparison still refuses any stated value the books do not show. The
three cases of the issue now have a stated way through, dry run and real run
agree, and a hand-kept asset carries forward at its stored value.

## Review corrections

- A carried classless asset with nothing booked gives the warning
  `CLOSE_YEAR_ASSET_NOT_DEPRECIATED` in the dry run and at the gate; a fully
  written-off asset at 0.00 does not.
- An asset not depreciated at all may omit `expense_account` and
  `accumulated_account`; a computed line without them is refused with
  `ASSET_DEPRECIATION_ACCOUNTS_REQUIRED`. Absent accounts are omitted from the
  stored register, so earlier registers serialize with their original bytes.
- Historical sealed depreciation from older builds is replayed from both
  historical calculations (no last-year remainder, under truncation and the old
  half-up rule), including a legacy zero-line amount alongside a stated
  `book_value_end`. An explicitly stated closing value is preserved.
- A reversed or kept-only-for-replay computed depreciation is not written into
  the sealed depreciation notes as a class method.
- The guide, input help and skill describe the paths for short and long
  non-12-month years, the old rounded-up adjustment, the mistyped-opening route,
  and leaving land, advances and investments out of `assets`.
- The review record covers the built binary in fresh synthetic homes; the later
  independent review findings are recorded in `issues/year-end-review-findings/`.

## How verified

- `cargo test` for the domain, process, ledger and CLI close-year suites,
  including one test per original case with dry-run/start equality, the two-year
  carry-forward, the empty-register refusal, the two `book_value_end` error codes
  explained in fi/en, and the review corrections.
- Built binary runs in fresh synthetic homes reproduced cases 1–3 and the
  carry-forward: case 1 sealed with the asset at 9 000.00, case 2's 10-month
  year sealed at its stated value and its next year computed again, case 3 kept
  the sealed voucher byte-identical and sealed the corrected year, and 2025
  showed the carried-asset warning until restated.
- Full local gate `scripts/ci-local.sh` and `scripts/check-user-guide.sh`.

## Decisions for later review

- **Optional accounts are optional only when no line is booked.** An asset
  without a class or a fully depreciated asset may omit both accounts; any asset
  for which the run books a line requires them. Alternative: require them for
  every asset (rejected: the issue asks the non-depreciated asset not to name
  them) or make them optional always (rejected: a booked voucher would have no
  account).
- **Legacy recognition uses both historical calculations.** The candidate must
  match the sealed voucher's full draft request hash. Alternative: keep the
  one-cent adjacency check; rejected because the remainder rule can change a
  last plan year by up to the accumulated cent drift, as the first review showed.
- **Old format is one-directional.** A build older than the proposal cannot read
  a register holding a classless asset; earlier sealed registers keep their
  bytes and verify. Alternative: a versioned register format; rejected as wider
  than the issue needs.

## Not included

Per-account register matching, new asset classes, proration for a fiscal year
that is not 12 months, and upgrades of older builds to read classless registers.
