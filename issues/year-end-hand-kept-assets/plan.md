# Plan: a way through the asset-register check for depreciation booked by hand

## What the check is for, and what stays

`asset_register_blocker` (`crates/process/src/close_year.rs`) refuses a close
when the register's total closing book value differs from the projected
balance of the fixed-asset accounts. It exists to catch a register that
silently disagrees with the books, for example a sold machine nobody named in
`removed_assets`. The comparison is not touched: one function, called by the
dry run, the start and the gate, exact to the cent.

What changes is what the register can hold. Until now an asset was in the
register only if the run computed its depreciation at the class's maximum
rate. The three cases of the issue are all assets whose year-end book value
comes from the user's own entries.

## The change

An asset in the `close-year start` input may give `book_value_end`, its book
value at the end of the year, and may leave `asset_class` out.

- No `asset_class`: the run computes and books nothing for the asset;
  `book_value_end` is required (`ASSET_BOOK_VALUE_END_REQUIRED`).
- `book_value_end` given: the register closes the asset at that value instead
  of opening value less computed depreciation, and stores it **without a
  class**. It must be whole cents in EUR, not negative and not above
  `book_value_start` (`ASSET_BOOK_VALUE_END_INVALID`).
- Both given: the class's depreciation line is still computed and booked, and
  the register closes at the stated value. This is what makes the remedy for a
  wrongly sealed depreciation work: the same asset with the same figures
  replays the sealed voucher by its natural key, corrections reverse it and
  book the right amount, and the stated value is what those corrections leave.
- Next year the asset is carried at the stored value with no class, so nothing
  is computed. A year in which the user depreciates it restates it with the
  carried figures and that year's `book_value_end`. To return to computed
  depreciation, the existing "name it in `removed_assets` and give it again"
  is used.

A stated value is not trusted: it only enters the register total, and the
unchanged comparison refuses it if the books do not show it.

Per case:

1. Depreciation by hand: asset without class, `book_value_end` 9 000.00,
   correction `6000/1160` 1 000.00.
2. First year of 10 months: the same; a classed asset is still refused there
   and the refusal now names this input. The next 12-month year removes the
   asset and gives it again with its class.
3. Rejected run that sealed 2 500.00: the same classed asset, a reversing
   correction, the right depreciation as a correction, `book_value_end`
   9 000.00. The sealed voucher is reused unchanged.

## Stored format

`AssetYear.asset_class` and `AssetInput.asset_class` become optional and are
left out of the JSON when absent; `AssetInput.book_value_end` is new and
optional. A register sealed by the current `main` build (checked on a home
closed with that build: `asset_class` always present) parses unchanged, and a
register without stated values serializes to the same bytes, so gate hashes
and the dry-run output of a home that passes today do not change (a unit test
pins the bytes). A build older than this change cannot read a register that
holds a classless asset. That is one-directional and only arises after the new
input has been used.

## The simplicity question

**What it reuses.** The existing `assets` input list and `AssetInput`, the
existing register and its `book_value_start − depreciation = book_value_end`
arithmetic, `plan_asset_year` as the one place the register is built,
`check_continues` as the one continuity rule, the existing totals comparison
as the only validation of a stated value, corrections for the user's own
entries, natural-key replay for the sealed voucher in case 3, and
`removed_assets` plus "give it again" for changing an asset's terms. No new
command, flag, store table, Run effect or gate.

**What repetition it removes or keeps.** It removes the two refusals that
pointed at each other (non-12-month year against register mismatch) by giving
both the same answer. Nothing is duplicated for the preview: the dry run and
the start both call `plan_assets` and `asset_register_blocker`. The absent
class is the single marker of "the user depreciates this"; there is no
separate flag that could disagree with it. One repetition remains on purpose:
the input requires `expense_account` and `accumulated_account` also for an
asset the run books nothing on, because `AssetYear` stores them, the
comparison takes the accumulated account from the register, and they are
needed the day the asset is given again with a class. Making them optional
would touch the stored type for no case in this issue.

**What it leaves out.** Matching register and books per account; new asset
classes or user-defined rates; proration for a fiscal year that is not 12
months; a warning when a carried classless asset has no depreciation booked
in a year (the register and the books agree, so it is not a mismatch); a
depreciation note in the liitetiedot for assets depreciated by hand (as
before, only computed lines produce notes); raising an asset's value (an
addition is a new asset).

## Alternatives rejected

- **An "I acknowledge the mismatch" flag.** Switches the check off for the
  whole close, so a forgotten disposal passes in the same year, and the next
  year's register is still wrong.
- **One input figure for "fixed assets outside the register"** added to the
  register total. Exact and needs no format change, but the register no longer
  holds every asset, nothing is carried (the figure is retyped every year),
  and it cannot express case 3, where the asset must be in the register to
  replay its sealed voucher.
- **A reserved asset class such as "own plan".** No format change, but it is a
  class without a rate in a table of rates, and the brief excludes new classes.
- **`book_value_end` always suppressing the computed line.** Simpler to
  explain, but case 3 then needs the plan to look into the ledger for a sealed
  voucher and rebuild its line; with the class kept as the switch, the user
  says which they mean and the plan stays a pure function of input and
  opening register.
- **Keeping the class on an asset with a stated value.** The next year would
  silently resume the class's maximum rate from a value another plan (or a
  wrong class, in case 3) produced.
- **Refusing a stated value on a carried classed asset.** Would need its own
  refusal; allowing a class to be dropped (never changed) in
  `check_continues` is one condition and the same rule as for a new asset.

## Tests

`crates/process/tests/it/close_year.rs`: one test per case with the dry run
and the start compared, the two-year carry-forward, the restored "equipment in
the books, empty register" shape, and the two error codes.
`crates/domain/src/closeyear.rs`: the stored bytes of an earlier build, the
planning rules. `crates/cli/tests/it/close_year_cli.rs`: the codes on the
command line, `explain` in both languages, the input help.
