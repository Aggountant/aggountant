# Prepare the financial statements

Once every month of the fiscal year is closed, you gather the material for
whoever prepares the financial statements (tilinpäätös) and record the
depreciation, accruals and corrections with the year-end run. The material is
the monthly reports and the sealed vouchers with their attachments. You can
show the owner a draft of the financial statements, but for now the finished
document to sign, with its notes, the board's proposal and the signatures, is
drawn up outside aggountant, with an accounting firm or a bookkeeper, or by
yourself.

## Before you start

- Every month of the year is recorded, closed and its VAT filed.
- The fiscal year has ended: the year-end run can start only after its last
  day.
- You know who prepares the financial statements and in what form they want
  the material.

## How to do it

1. **Check the state of the year.**

   > Show the state of the months of 2026 and check the voucher chain.

   The agent shows each month's state and checks the chain. Every month must
   be `sealed` and `vat_filed true`. The year-end run requires only that the
   months are closed, so checking the VAT returns is up to you.

2. **Ask for the report for the fiscal year's last month.**

   > Make a monthly report for December in HTML.

   The report has the balance sheet at the end of the fiscal year's last
   month and the income statement since the start of the fiscal year.

3. **Gather the material to hand over.** Ask the agent to put the monthly
   reports, the list of vouchers and the archived attachments into a folder
   you can give to the preparer. Tell the preparer the opening balances and
   anything else they need to know, for example purchases that will be
   depreciated.

4. **Agree with the preparer what goes into the year-end run.**
   Depreciation, accruals and corrections belong to the year that has ended,
   whose months are already closed. The year-end run (`close-year`) records
   them in the first open period of the next year and attributes them to the
   year that has ended, so they show in the right year's result. Agree
   whether the preparer gives you the assets to depreciate, the accruals and
   the corrections for the run.

   In the first financial statements you do with aggountant, you give every
   asset and its book value at the start of the year, taken from the
   previous financial statements. When a year is sealed, aggountant stores
   the assets and their book values at the end of the year, and the next
   year's run continues from them. From then on you give only new
   acquisitions and say which assets were sold or taken out of use.

   The run calculates depreciation at the asset class's maximum rate. If the
   company depreciates an asset by another plan, or the fiscal year is not 12
   months (shorter or longer), give that depreciation as a correction and give
   the asset with its book value at the end of the year instead of a class.
   Every depreciable fixed asset in the books is given either way, because the
   run compares the assets with the books; land, advances, investments and
   other non-current receivables (`1060`, `1100`, `1190`, `12xx`) are outside
   the register and are not given
   in `assets`. An asset that is not depreciated at all
   need not name depreciation accounts; otherwise they are given. A carried
   asset without a class for which no depreciation is booked gives the warning
   `CLOSE_YEAR_ASSET_NOT_DEPRECIATED`. More in
   [What works and what doesn't](../reference/status.md#year-end-financial-statements).

   Every row and subtotal of the income statement and balance sheet shows the
   previous fiscal year's figure beside it. When the previous year is sealed
   in aggountant, its figures come from the ledger automatically. If it was
   sealed with an earlier row layout, the comparison is recomputed account by
   account in the current layout and the statements say it was reclassified;
   the earlier sealed statements are not changed. In the first financial
   statements you do with aggountant, give the adopted financial statements'
   rows of the previous year in the `comparison` input using the statements'
   `row_id` codes. The program checks that the rows add up, that the balance
   sheet agrees with the opening balances when the ledger has earlier-year
   activity or an opening voucher dated in the closing year, and that the
   result agrees with equity, and refuses naming the row when something does
   not agree. An "of which" row without its parent or larger than its parent is
   refused. If neither earlier-year activity nor an opening voucher in the
   closing year exists, the row, balance and result checks still run, and the
   comparison records that it could not be checked against opening balances.
   If the previous year is sealed in aggountant but its figures cannot be
   shown in the current statement layout (for example an account the new layout
   refuses), give its adopted rows as `entered` instead; the dry run names the
   account under the `comparison-required` blocker. State explicitly that a
   company's very first fiscal year has no comparison (`first_fiscal_year`);
   missing `comparison` input is never taken as a first year. A mid-year
   change of system in the first fiscal year is allowed: if its opening
   balances contain an earlier year's result or retained earnings, the dry run
   and the gates warn with `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT` naming the
   account, such as `2250`, without blocking the close. An opening voucher
   dated the last day before the first fiscal year is a documented way to
   start and warns with `CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY`; a voucher in
   an earlier fiscal year that is more than that opening balance makes the
   declaration false and is refused. A previous
   year of another length keeps its dates in the comparison. A row that either
   year does not show is zero for that year. The comparison is part of the
   statements you approve and that are sealed, so a changed comparison needs a
   new approval.

   **Income tax.** On the second chart edition the run computes the corporate
   income tax from the books after the other year-end entries and proposes the
   tax entry with the first approval. Tax expense accounts are added back,
   accounts the chart data marks as non-deductible are added back, half of
   entertainment expenses is added back, and tax-free income is deducted. The
   rate and rules ship as dated data with their source: 20 % for tax year 2026
   and 18 % from tax year 2027; the tax year is the calendar year in which the
   fiscal year ends, also for a fiscal year of another length. A year without a
   confirmed rate is refused. A non-zero balance on a general account that may
   hold such items (for example `7790` other operating expenses) is asked about
   by the account's name once: give the amount and reason in
   `income_tax.differences` with the account number. Other differences the books
   do not show are given there with a reason: non-deductible items inside a
   general account, tax-free income, and a depreciation difference between
   accounting and taxation. Confirmed losses of earlier years are given with
   their year and amount (`income_tax.losses`); when losses are given the run
   asks for each loss year whether ownership changed by more than half
   (`ownership_change`) and does not decide whether the losses are forfeited. A loss for the year gives no tax and shows the loss
   to carry forward. The tax is rounded to the cent half up as one named
   assumption, because the law does not state a rounding rule. Prepayments are
   the balance booked on `8900`; the proposed entry books the tax and, against
   the prepayments, the rest on the second chart edition's accrual liability
   `2761` or receivable `1751`. If a tax entry is already booked by hand, the
   program does not book a second one; it compares its computation with the
   booked entry and reports the difference. On the first chart edition, or when
   you choose `{"mode":"not_computed"}`, you can still give the tax as a
   correction (`corrections`); the statements then say the program did not
   compute it. The program does not decide group contribution, basket-sourced
   income, participation exemption, or the tax return itself.

5. **Check the preview before the run.**

   > Show the preview for 2026: one machine of 2,000.00 euros in machinery
   > and equipment.

   The agent shows the assets, the method, the rate and the depreciation, the
   income tax computation line by line with its accounts or input and its rule,
   and the income statement and balance sheet as they would be with the input's
   depreciation, accruals and corrections included: the result before taxes,
   taxes, the profit or loss for the year, total assets and the previous
   year's comparison figures, with the maturity notice, blockers and warnings
   that the real run would show. Check these
   figures with the preparer before starting the run; the real run on the same
   books and input gives the same statements. Depreciation is rounded down to
   the cent so it cannot exceed the maximum tax amount, and in the last year of
   a straight-line plan it takes the cent remainder so the asset is fully
   depreciated on plan. The dry run writes nothing. Negative equity and unfiled
   VAT periods are warned about but do not stop the seal. The run also warns
   when a carried asset without a class has no depreciation booked
   (`CLOSE_YEAR_ASSET_NOT_DEPRECIATED`) and when fixed-asset accounts outside
   the register's scope (land and advances, investments and non-current
   receivables) hold balances (`CLOSE_YEAR_ASSET_OUTSIDE_REGISTER`). The asset
   register must match the balances of the depreciable fixed-asset accounts
   (land, advances, investments and non-current receivables are outside it);
   if an asset sold or scrapped is missing from
   `removed_assets`, the run refuses and gives the account, ledger balance,
   register value and difference. If the close needs the previous year's
   figures and `comparison` is missing, the dry run still shows every other
   blocker, the warnings and the current year's draft statements without a
   comparison column, marked `comparison_missing`, and lists the named blocker
   `comparison-required` saying what to give (including the `entered` rows for
   a sealed previous year the current layout cannot show). The real run still refuses
   before creating anything, and a comparison that is given but wrong is
   refused by row in the preview too; no statements without a comparison can
   be approved or sealed.

6. **Show the owner the draft before the run.**

   > Show the draft of the 2026 financial statements.

   The agent makes the draft as an HTML file and gives it to you. You can open
   it on a phone or a computer, or print it. The file goes to a folder the
   agent chooses, and only your user account can read it. Every draft is a new
   file: an earlier one is never replaced.

   The draft is in Finnish. It starts with a list of everything still to be
   settled before signing. Then come the result and the position in a few
   sentences, and the income statement and the balance sheet. In them the parts
   of a group are under its heading and the total follows the parts, and a
   sentence under each main row says what the row means. The figures are the
   same as in the year-end run.

   All open periods are one point, for example “Kaudet 1–6/2026 ja
   12/2026”. Months before the company's first voucher in this program belong
   to the earlier system: their VAT returns are not reported as missing, and an
   empty such month only has to be closed with `aggountant run start
   close-period --period <period>` and approved. The program does not mark
   empty months closed by itself, because a period's state is the bookkeeping
   state and the basis of its VAT return. If the books were moved from another
   program during the year and the opening vouchers are not marked, the draft
   asks once which vouchers are opening balances; opening balances are the
   opening position, not events of the year, and the questions about equity
   and loans to management still ask what happened before the move because the
   program does not know it. The question about events after the year sets
   out that it can be answered only after the year has ended.

   Read the list at the start first. Answer the questions in your own words by
   number, for example “2 Maija Malli alone, 3 yes, 4 none of these”. What
   rarely happens is in one question: if something in it concerns the company,
   the next draft asks about it in more detail. In the other points *Puuttuu*
   is missing information, *Tarkista* is something to check, and *Tee* is an
   action to take. The agent records the answers one at a time and reads back
   what would go into the notes. The program takes the size class, the methods
   of the depreciation it computed and the changes in equity from the books.
   The new draft shows the company
   details, the notes you have answered and the board's proposal. If you
   correct an answer, the earlier one is kept. If a figure the answer relied
   on changes, the draft asks again. It never guesses a missing comparison
   or due date.

   The date and signatures are completed separately. Draft answers do not
   change the year-end run or count as approvals.

   The draft cannot be signed: it has no signature lines, and every printed
   page says Luonnos (draft). Making it changes nothing in the books or the
   year-end run. When something changes, ask for a new draft.

7. **Start the run and approve its steps.**

   > Run the year-end close for 2026: one machine of 2,000.00 euros in
   > machinery and equipment, no accruals and no corrections.

   The run asks for the approvals in turn, and before each one the agent
   shows you what you are approving:

   1. the adjusting entries: the calculated depreciation, the accruals and
      the corrections
   2. the balance sheet breakdowns (tase-erittelyt)
   3. the notes (liitetiedot): the methods and rates of computed
      depreciation; depreciation given or reversed as a correction does not
      appear in them
   4. the financial statements: the income statement and the balance sheet

   The year-end run uses the rows in Annexes I and V of the Finnish
   Government Decree 1753/2015 (PMA, Finlex). Check the operating result,
   the result before appropriations and taxes, and the profit or loss for
   the year. Financial items, appropriations, income tax and other direct
   taxes appear separately. The balance sheet shows the equity items
   individually and takes the year's result from the income accounts and
   expenses. It shows a VAT refund as a receivable even if it is on a VAT
   liability account, and a bank overdraft as a current liability. If the run
   cannot place a balance reliably, it stops and names the account. Generic
   accounts that do not by themselves identify the item's nature remain
   refused: `4100` stock change, `8010` dividend income and `6100` impairment.
   When refusing, the run names the accounts to use for the same item. Choose
   the account by the item's nature: the change in stocks of materials and goods
   is `4110`, the change in finished and unfinished products `4200`, and
   production for own use `4300`; impairment of non-current operating assets is
   `6110` and exceptional impairment of current assets `6120`, while impairment
   of investments and financial securities is a financial item (`8360` and
   `8370`). Other financial income such as dividends on current-asset
   investments and exchange gains is `8001`; income from other non-current
   investments is `8040`, from participating interests `8020` and from group
   companies `8030`; the group portions of other investment income and interest,
   and interest to group companies, are `8041`, `8050` and `8320`, the group
   contribution is `8840`, and group receivables and debts are `1240`,
   `1722`/`1723`, `2521`/`2731`.
   Do not guess the row: if the item's nature is unclear, settle with the
   preparer, and correct a balance booked to the wrong generic account with a
   correction voucher to the account that identifies its nature. If there is
   no such account, arrange the separate presentation with the preparer or
   leave the entry pending until the chart is updated. A balance on the wrong side of its account with no matching row on
   the other side is also refused and the account is named; correct it to the
   right account and side with a correction voucher before approving the
   statements. The preview and statements approval show a notice listing
   balances presented as current (`accounts`) and as long-term
   (`long_term_accounts`). Check the due dates: move any portion of a current
   balance due later to a suitable long-term account of the same nature, and
   the instalment of a long-term balance due within one year to a short-term
   account before approval. Investments `1800` and `1810` are not receivables.
   Long-term trade receivables have their own account `1701`, loan receivables
   `1711`, advances received `2522` and trade payables `2523`, and long-term
   receivables from associated and group companies have `1721`, `1723` and
   `1240`. When the chart has a long-term account for the row, the accounts
   establish the split and the draft shows the parts directly without asking for
   a schedule. Even when the whole balance is on the short-term account, the
   draft's due-date list and notice remind you to check the dates and move the
   portion due after a year to the suitable long-term account before approval.
   Other rows without a long-term account, such as other receivables and
   accruals, are shown as due within a year in the same list. Only for loan
   receivables on the first chart edition, which has no long-term account for
   them, does the draft ask which part of the balance falls due within a year.
   For that row, and for any other row without a long-term account where a part
   falls due later, record the dated evidence in the
   `maturity` schedule of the close input (`version` 1, `period` `current` or
   `entered`, `row_id`, `long_term` and `source`). The draft then shows the two
   parts on their own rows and stops asking. An explicit `0.00` confirms the
   whole balance is current. The schedule never overrides a split the accounts
   already establish, never changes a statement amount, and is bound with the
   approval and archive; a changed balance that makes the split invalid refuses
   the input, and a sealed year's verified supplement is read for the next
   comparison. If an older sealed year has no supplement for a row whose chart
   cannot express the split, give its dated split as an `entered` row; a split
   the previous year's accounts already express is refused. Confirm the derived
   due-date list with one `maturity` answer (`confirmed: true`) once it matches
   the contracts. The new layout does not change
   previously sealed statements or the company's chart. Check the previous year's comparison on every row and subtotal. The
   comparison is part of the content you approve and is written to the archive
   with the statements. If the comparison was reclassified, check that its
   figures agree with the previous financial statements.

   An approval covers exactly the content the agent showed you. The first
   approval seals the depreciation and accrual vouchers into the books
   permanently. Each correction is sealed as a voucher of its own before
   that, and the agent asks for your approval of each one separately. If you
   reject a step, the run ends, but the vouchers already sealed stay in the
   books. The last approval seals the fiscal year, and it cannot be undone. The run then
   writes the approved statements, balance sheet breakdowns and notes to
   `archive/<year>/tilinpaatos.json` in the company home.

<details>
<summary>Commands the agent runs</summary>

```sh
aggountant period show --period 2026-12
aggountant fiscal-year show --year 2026
aggountant voucher verify
aggountant voucher list --posting-from 2026-01-01 --posting-to 2026-12-31
aggountant report statements --period 2026-12 --company "Esimerkki Oy" \
  --format html --output esimerkki-2026-12.html
aggountant close-year start --dry-run < close-year-2026.json
aggountant close-year document show --output luonnos-2026-1.html \
  < close-year-2026.json
aggountant close-year document show --run-id cy-… \
  --output luonnos-2026-2.html
aggountant close-year document update < answer.json
aggountant close-year start < close-year-2026.json
aggountant close-year seal-correction --run-id cy-… --correction <id>
aggountant close-year show --run-id cy-…
aggountant close-year answer --run-id cy-… --gate ApproveAdjustments --answer approve
aggountant close-year show --run-id cy-…
aggountant close-year answer --run-id cy-… --gate ApproveTaseErittelyt --answer approve
aggountant close-year show --run-id cy-…
aggountant close-year answer --run-id cy-… --gate ApproveLiitetiedot --answer approve
aggountant close-year show --run-id cy-…
aggountant close-year answer --run-id cy-… --gate ApproveStatements --answer approve
```
</details>

## Done when

- The preparer has the year's reports, vouchers and attachments.
- The year's depreciation, accruals and corrections are recorded with the
  year-end run and the fiscal year is `sealed`, or you have agreed otherwise
  with the preparer.

## Limitations

- The run attributes only its own entries to the year that has ended. A
  voucher you record yourself in a period of the next year shows in the next
  year's result.
- A draft of the financial statements can be shown, but the finished document
  to sign, with its notes, the board's proposal and the signatures, filing it
  with the trade register and the company's tax return are still done outside
  aggountant.

More detail: [What is ready and what is not](../reference/status.md#year-end-financial-statements).

## If something goes wrong

- If the run is interrupted, the agent can show the open step again later.
- `OUTPUT_EXISTS` when making a draft: a file with the same name already
  exists and is not replaced. Give the new draft a new name.
- If the fiscal year has not ended yet, the run is refused with the blocker
  `year-not-ended`, which names the first possible day.
- `CLOSE_YEAR_BLOCKED` with blocker `asset-register-mismatch`: the asset
  register does not match the depreciable fixed-asset account balances (land,
  advances, investments and non-current receivables on `12xx` are outside the
  register). The message
  gives the accounts, ledger balance, register value and difference. Check
  that every depreciable fixed asset in the books is in the register, every
  register item is in the books, and every sale or scrapping is recorded and
  named in `removed_assets`. An asset whose depreciation you record yourself as a
  correction is given without a class and with its book value at the end of
  the year (`book_value_end`); leaving it out gives this refusal. A company
  with fixed-asset balances but no register gets the same refusal with
  guidance.
- `ASSET_BOOK_VALUE_END_REQUIRED` and `ASSET_BOOK_VALUE_END_INVALID`: an
  asset was given without a class and without its book value at the end of
  the year, or with a book value that is negative or above the one at the
  start of the year. Give the value the asset has in the books at the end of
  the year.
- `ASSET_DEPRECIATION_ACCOUNTS_REQUIRED`: an asset for which the run books
  depreciation omits its expense or accumulated-depreciation account. Give
  both, or leave the class out and give the book value at the end of the year
  and the depreciation as a correction.
- `STATEMENTS`: the statements could not be computed or the comparison does
  not agree. The message names the row or account. Check the first financial
  statements' `comparison` rows, the previous year's figures or the opening
  balances, and fix the input or posting before approval. In a dry run, a
  missing required comparison (including one for a sealed previous year whose
  figures cannot be shown in the current layout) is shown as the blocker
  `comparison-required` with the draft statements marked `comparison_missing`;
  the real run still refuses it.
- `CLOSE_YEAR_NEGATIVE_EQUITY`, `CLOSE_YEAR_VAT_UNFILED`,
  `CLOSE_YEAR_ASSET_NOT_DEPRECIATED`,
  `CLOSE_YEAR_ASSET_OUTSIDE_REGISTER`,
  `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT` and
  `CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY` are warnings: they appear in the dry
  run and at the gates and do not stop the seal when the figures are correct.
  `CLOSE_YEAR_VAT_UNFILED` tells periods before the company's first voucher
  apart as belonging to the earlier system; those are not unfiled returns of
  this program. Check the negative equity, the unfiled VAT periods, an
  undepreciated carried asset, balances on fixed-asset accounts outside the
  register and a first-fiscal-year declaration whose opening balances name an
  earlier result or an opening voucher dated in an earlier fiscal year before
  the final approval anyway.
- Only one close-year run may be open for a fiscal year. Starting another is
  refused with `CLOSE_YEAR_ALREADY_OPEN`, and the message names the existing
  run and the commands to continue or reject it.
- After a rejected run, a new run reuses the original posting date of
  depreciation, accruals and corrections that are already sealed, so they are
  not recorded again. If you change the amount or other details of an already
  sealed entry, the run is refused with `CLOSE_YEAR_ADJUSTMENT_CHANGED`, the
  message names the voucher, and the difference is given as a new accrual or
  correction. For a depreciation, reverse the sealed depreciation and book the
  right amount as corrections, and state the asset's `book_value_end`. If the
  sealed depreciation came from a lower mistyped opening value, give that old
  asset unchanged with `book_value_end` 0.00 and reverse its voucher, and give
  the real asset under a new `asset_id` with the right figures.
- If the content has changed since the step opened, the agent cannot show it
  and you cannot approve it. Reject the step and start the run again.
- If you give an asset carried from the previous year a figure other than
  the sealed year's, the run refuses.
- If writing `tilinpaatos.json` fails, the agent tells you and writes the
  file again by continuing the run. The books are correct either way.
- `INCOME_TAX_INPUT_REQUIRED` with the blocker `income-tax-input-required`: a
  general account has a balance whose tax treatment has not been given, or
  a loss entry has no answer about a change in ownership. Give the amount and
  reason in `income_tax.differences` or give each loss `ownership_change`;
  you can also give the tax as a correction with `{"mode":"not_computed"}`.
- `INCOME_TAX_RATE_UNCONFIRMED`, `INCOME_TAX_RULE_UNCONFIRMED`,
  `INCOME_TAX_INVALID` and `INCOME_TAX_UNAVAILABLE`: the tax year or loss year
  has no confirmed rate or rule, the input contradicts the chart or rules, a
  loss has expired, or the chart edition has no tax accrual accounts. Read the
  message; give the tax as a correction in `not_computed` mode if needed.
- `PERIOD_NOT_SEALED`: the monthly report for the next fiscal year's months
  is refused until this year is sealed, because its balance sheet starts
  from this year's closing balances. Recording, closing months and filing
  VAT in the new year do not wait. More on the page
  [See how the month went](monthly-report.md#if-something-goes-wrong).
- If an earlier, unfinished year-end run already recorded some entries,
  include the same assets, accruals and corrections with the same figures in
  the new run. Otherwise the run refuses to start or to seal the year and
  names the missing entries. What you approve has to cover every year-end
  entry in the books, including one the earlier run recorded in the new year
  but did not yet attribute to the year being closed, which would otherwise
  stay in the new year's result. If such an entry was wrong, include it all
  the same and reverse it with a correction in the new run. If it was a
  depreciation, give the same asset with the same figures, the reversal and
  the right depreciation as corrections, and the asset's book value at the
  end of the year (`book_value_end`) as those corrections leave it. If the
  sealed depreciation came from a lower mistyped opening value, give the old
  asset unchanged with `book_value_end` 0.00 and reverse its voucher, and give
  the real asset under a new `asset_id` with the right figures. Once one
  run has sealed the year, any other open run for it can only be rejected.

## See also

- [For bookkeepers](../concepts/for-bookkeepers.md)
- [Periods, closing and the fiscal year](../concepts/periods.md)
- [See how the month went](monthly-report.md)
