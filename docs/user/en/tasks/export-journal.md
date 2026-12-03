# Export the books to hledger

You can export the sealed vouchers to a text file that general-purpose
accounting tools read (an hledger journal, so-called plain text accounting).
With those tools you get balances, account registers and your own queries
without aggountant. The export does not change the books.

## Before you start

- The vouchers you want in the file are sealed. Drafts, previews and refused
  vouchers are never included.
- If the range belongs to a new fiscal year, the previous fiscal year is
  sealed with the year-end close, as for the monthly report
  ([`PERIOD_NOT_SEALED`](#if-something-goes-wrong)).
- If you want to check the file, [hledger](https://hledger.org) is installed.
  aggountant does not need it.

## How to do it

1. **Ask the agent.**

   > Export March's books to an hledger file.

2. **The agent exports** the sealed vouchers of a month, a quarter or a whole
   fiscal year to a file and tells you how many vouchers it holds and where it
   was saved.

3. **Check the file.**
   - The balances of the whole file equal the monthly report for the same
     month: balance-sheet accounts match the balance sheet at the end of the
     month, and income and expense accounts the result since the start of the
     fiscal year.
   - If the range starts after the fiscal year does, the file's first
     transaction is "Avaavat saldot" (opening balances). It holds each
     account's balance on the day before the range: the fiscal year's opening
     balances plus the year's earlier vouchers. In hledger, the query
     `not:tag:opening` gives the range's own transactions.
   - Each transaction's code is the voucher number, and its tags carry the
     voucher's chain hash (`hash:`) and document date. The VAT code is a tag
     on the posting (`vat:`). The voucher number finds the sealed voucher in
     aggountant.

<details>
<summary>Commands the agent runs</summary>

```sh
aggountant export journal --period 2026-03 --output esimerkki-2026-03.journal
aggountant export journal --fiscal-year 2026 --output esimerkki-2026.journal
aggountant voucher show 5
```

`--period` takes a month (`2026-03`) or a quarter (`2026-Q1`), and
`--fiscal-year` a whole fiscal year by the year it ends in. Without `--output`
the journal is printed. The program never writes over an existing file.

With hledger you can check the file and query it, for example:

```sh
hledger -f esimerkki-2026-03.journal check --strict
hledger -f esimerkki-2026-03.journal balance
hledger -f esimerkki-2026-03.journal incomestatement not:tag:opening
hledger -f esimerkki-2026-03.journal register tag:vat=sales-domestic-standard
```
</details>

## Done when

- The program answers `wrote hledger journal for 2026-03-01..2026-03-31 to …`,
  and `hledger balance` shows the same account balances as March's monthly
  report.

## Limitations

- The export writes only the hledger format, and one export covers at most
  one fiscal year. The other limits are on
  [What is ready and what is not](../reference/status.md#export-to-other-tools).

## If something goes wrong

- `EXPORT_RANGE_SPANS_FISCAL_YEARS`: the quarter falls on two fiscal years.
  Export its months separately.
- `OUTPUT_EXISTS`: a file with that name already exists. Give a new name.
- `PERIOD_NOT_SEALED`: the previous fiscal year is not sealed yet, as
  [See how the month went](monthly-report.md#if-something-goes-wrong)
  explains.

## See also

- [See how the month went](monthly-report.md)
- [For bookkeepers](../concepts/for-bookkeepers.md)
- [What is ready and what is not](../reference/status.md)
