# What is ready and what is not

aggountant is at version 0.2 and already keeps the books of a few Finnish
companies that have no accounting firm. Features are added as these companies
meet new situations, so ordinary monthly work is in good shape and rarer
cases are filled in step by step. Commands and file formats may still change
between versions.

Below, by topic, is every limitation: what does not work, why, and what you
do instead. The identifier in parentheses is the issue that tracks the
limitation. The issues are in the project's
[GitHub repository](https://github.com/aggountant/aggountant) under `issues/`.

## Overview

These are ready for real bookkeeping:

- recording vouchers and archiving their attachments
- importing bank statements (camt.053 and camt.052)
- recording ordinary purchase receipts with their VAT treatment
- closing a month
- monthly reports
- the VAT return, directly to the Tax Administration or by hand in OmaVero
- reporting tax-free travel allowances to Tulorekisteri
- the employer's separate report to Tulorekisteri for months without wages
- the year-end entries and sealing the fiscal year with the year-end run.

The program also contains the payroll run, aggountant's own automatic receipt
search and consultation for unusual receipts, but they cannot yet be used for
real bookkeeping. They are described below.

## Installation

aggountant runs on macOS and Linux. There is a ready-made installation
package for Apple Silicon Macs and for Linux (arm64 and x86_64); on an Intel
Mac aggountant is compiled from source with the Rust toolchain. Windows has
not been tested. The
instructions are in
[Install aggountant and its skills](../start/install.md).

## Bank statement

- Every confirmed transaction needs an entry. If even one is missing
  (`MISSING_ASSIGNMENT`) or refers to an account that is not in the chart of
  accounts (`ACCOUNT_NOT_FOUND`), the whole statement is rejected and nothing
  is sealed. The payment row of a receipt already recorded needs an entry
  too: it is recorded
  [against the receipt's payable](../tasks/record-receipts.md#when-the-purchase-is-also-on-the-bank-statement).
- Only Holvi's statement has been tried. Other banks' camt files may work.
  Reading a statement shows whether its transactions take the opening balance
  to the closing balance; after the first import, also check that the bank
  account balance matches the statement.
- Sales VAT is not split out from the statement. A sale that includes VAT is
  recorded as a manual entry, and the customer's payment from the statement
  against trade receivables (`vat-sales-expansion`).
- The preview binds your approval only when the agent passes the preview's
  identifier to the seal. The seal then refuses anything that changed since
  the preview (`IMPORT_PREPARATION_CHANGED`). Without the identifier the seal
  is not checked against any preview.
- The program does not link a receipt to its payment row. They meet on the
  trade payables account 2700 (or 2740), but the program does not check that
  every receipt gets paid or that the same purchase has not also been
  recorded as an expense from the statement row. At the end of the month,
  check that the trade payables balance is only the sum of unpaid invoices.
- A transfer between the company's own accounts is recorded through a
  transfer account when the statements of both accounts are imported. The
  chart of accounts has no dedicated transfer account, so 1730 Muut
  lyhytaikaiset saamiset is used (`chart-dedicated-transfer-account`). The
  program recognises an account as imported only after its first statement.
  One voucher cannot stand for transactions on two statements, so a transfer
  recorded directly against the other bank account is fixed with a correction
  voucher (`bank-event-several-per-voucher`,
  [Import a bank statement](../tasks/import-bank-statement.md#when-you-move-money-between-your-own-accounts)).

## Receipts and entries

- Consultation for unusual receipts is not in use. The program has a route
  (`capture-receipt start`) in which only the details you approved would go
  out, but there is no connection to a consultation service behind it. The
  agent asks you or your bookkeeper.
- aggountant's own receipt search is not in use, because the `hunt-receipts`
  command is not connected to a real email or online shop account. The agent
  can look for receipts with its own tools wherever you have given it access.
  Otherwise searching is manual work.
- The receipt route does not handle partial deduction rights or imports. The
  agent tells you if a purchase is one of those, and you then ask your
  bookkeeper.
- There is no separate correction command. A correction is recorded as an
  ordinary manual entry: [Correct a wrong voucher](../tasks/correct-voucher.md).
- An expense claim can be collected as a draft of trips and receipts
  ([Collect an expense claim](../tasks/collect-expense-claim.md)), and
  aggountant computes the trips' tax-free allowances, but the claim cannot be
  approved or booked yet. The agent records a claim's receipts through the
  receipt route and its mileage and per diems as a manual entry. Approval
  and booking wait to be built (`expense-claim-approve-seal`). A travel
  advance and its offset are recorded by hand:
  [Record a travel advance and its settlement](../tasks/record-travel-advance.md).
  The computation classifies trips from the
  [regular-workplace register](../tasks/record-regular-workplace.md).
- A single voucher's postings are visible only to the agent, because without
  `--json`, `voucher show` shows only the number and the hash. Ask the agent
  to show the voucher's postings.

## Fiscal year and periods

- A fiscal year other than the calendar year is closed monthly. Quarterly
  closing is available only for calendar fiscal years.
- You cannot close both months and quarters in the same year. Monthly is the
  recommended and tried option.
- Two fiscal years cannot end in the same calendar year. A change of fiscal
  year is made with one transition year of at most 18 months.
- A fiscal-year definition cannot be changed. It can be followed by a new
  one, but not in a way that would move recorded vouchers to another fiscal
  year.
- Depreciation is not calculated for a fiscal year that is not 12 months
  long. Calculate that year's depreciation yourself and give it to the
  year-end run as a correction, so it is attributed to the right year, and
  give each asset without a class and with its book value at the end of the
  year, as described under
  [Year-end financial statements](#year-end-financial-statements). An asset
  carried from the previous year with a class is also marked as removed. In
  the next 12-month year, mark the asset as removed and give it again with
  its class to have its depreciation calculated.

## VAT return

- aggountant does not pay the tax. When a direct return has tax to pay, the
  run ends once the return is filed and shows the amount, the account and the
  due date; pay the tax yourself with the OmaVero reference.
- The Tax Administration's bank account number is given every time: the
  agent gives the filing run the account number shown in OmaVero. The program
  does not know the payment reference (`tax-payment-references`).
- A replacement return does not pay. A filed return
  [is corrected with aggountant](../tasks/file-vat-direct.md#correct-a-return-that-has-been-filed),
  but the program does not calculate the difference to pay or to be refunded:
  it shows on the tax account in OmaVero. A replacement return has not yet
  been sent to the Tax Administration's production service.
- aggountant does not make the EC sales list (yhteenvetoilmoitus). The VAT
  return takes the values of EU sales of goods and services (fields 311 and
  312) and of exports and other zero-rated sales (309) from the books, but
  the EC sales list is filed in OmaVero (`vat-ec-sales-list`).
- An EU sale or another zero-rated sale cannot be recorded in the same
  voucher as a purchase (`VAT_STRUCTURE`). Record the sale and the purchase
  as two vouchers, so that the sale's value goes to field 309, 311 or 312.
- A period whose VAT is negative because of corrections cannot be filed with
  aggountant. One example is a month whose only sale is a credit note. The
  error misleadingly names the currency (`VAT_CURRENCY`). File the return in
  OmaVero (`vat-negative-period-filing`).
- A VAT posting that lacks its VAT code and is found after the close cannot
  be corrected into the return in aggountant, because the return is
  calculated from VAT-coded postings. Voucher validation warns about an
  uncoded VAT posting, and the VAT return preview shows it
  (`VAT_ACCOUNTS_UNRECONCILED`) already on the open month, when a correcting
  voucher still fixes it. A closed month cannot be reopened for correction,
  so then
  [file the return in OmaVero with corrected figures](../tasks/file-vat-omavero.md#if-something-goes-wrong).
- Direct filing also works for quarterly periods, but in real use it has
  been tried with monthly periods.
- aggountant does not prepare Ilmoitin.fi files.

## Payroll

[Calculate an hourly or weekly wage](../tasks/compute-hourly-pay.md) previews
one supported cash wage and its voucher proposals. It can also write the
employee's payslip to a local file in the company home; the program sends it
nowhere. aggountant does not pay or report cash wages. The legacy `run-payroll` command refuses new calculations
and cannot continue an approved run. You can reject a run awaiting approval
without a filing connection. For an already approved run, inspect `run show`
and reconcile any attempted postings, payments or filings before replacing it.
Use a payroll service for other wages and [record the voucher manually](../tasks/record-other-entries.md).

## Tulorekisteri and employees

- aggountant reports only tax-free travel allowances to Tulorekisteri:
  mileage allowances (311) and per diems (331) for one income earner at a
  time. The
  [replacement report and the cancellation](../tasks/report-travel-allowances.md#correct-an-accepted-report)
  of an accepted report are also made with aggountant.
- aggountant files
  [the employer's separate report](../tasks/file-employer-report.md) only for
  months without wages: "No wages payable" and, for months in which only
  tax-free travel allowances were paid, a health insurance contribution of
  €0. That filing command refuses a month with wages (`EMPLOYER_REPORT_WAGES_UNSUPPORTED`). File that month in
  the e-service and give the reference to the agent. Correcting pension
  insurance details and cancelling a report are also done in the e-service.
- The [separate report is due on the 5th of the following month](https://www.vero.fi/en/businesses-and-corporations/taxes-and-charges/being-an-employer/how-to-report-wages-and-employers-contributions/),
  or the next business day if the 5th is a Saturday, Sunday or other holiday.
  `payroll compute` shows the adjusted date; the `file-wage employer-report`
  filing workflow shows the unadjusted 5th.
- The employee register is not encrypted; the data is stored in plain text.
  The same goes for the regular-workplace register, which may hold a home
  address.
  The only protection is that the file is kept out of git. Keep the home
  directory and its backups for your own use only.
- The [payee entry form](../tasks/report-travel-allowances.md) needs a
  terminal at least 40 columns by 20 rows with the alternate screen enabled.
  It does not protect revealed values from screen sharing or session recording.

## Year-end financial statements

Once all the year's months are closed, the year-end run (`close-year`)
calculates depreciation and accruals. Because the year's months are already
closed, the run records them, and the corrections you give it, in the first
open period of the next fiscal year and attributes them to the closing fiscal
year. So they show in the closing year's income statement and balance sheet,
and the next year starts from balances that include them. The run then goes
through four approvals (adjusting entries, balance sheet breakdowns, notes
and statements) and seals the fiscal year. The seal cannot be undone. The
steps are in [Prepare the financial statements](../tasks/year-end.md).

- Depreciation is calculated at the asset class's maximum rate and rounded
  down to the cent; the last plan year of straight-line depreciation takes the
  cent remainder. A sealed year stores the assets and their book values,
  and the next year-end run depreciates them from there. The register must
  match the depreciable fixed-asset account balances (land, advances,
  investments and non-current receivables on `12xx` are outside it), or the run
  refuses. Balances on fixed-asset accounts outside the register and an
  undepreciated carried asset without a class are warned about.
- An asset whose depreciation you record yourself (the company depreciates
  less in some year, follows another plan, or does not depreciate the asset),
  if it is a depreciable fixed asset, is still given to the run: without a
  class and with its book value at the end of the year (`book_value_end`),
  and its depreciation as a correction. Land, advances, investments and
  non-current receivables (`1060`, `1100`, `1190`, `12xx`) are not given in
  `assets`.
  The register holds it at that value and nothing is calculated for it, in
  that year or later. Each year you give it again with its new book value at
  the end of the year; to have its depreciation calculated again, mark it as
  removed and give it again with its class. An asset that is not depreciated
  at all may leave its depreciation accounts out.
- The run does not record the sale or scrapping of an asset. Record it
  yourself and mark the asset as removed.
- The dry run shows the income statement and balance sheet as they would be
  with the input's depreciation, accruals and corrections included, including
  the result before taxes, taxes, the profit for the year and total assets.
  It writes nothing, and the real run gives the same statements.
- On the second chart edition the run computes the corporate income tax from
  the books after the other year-end entries and proposes the tax entry with
  the first approval. Rates and rules ship as dated data with their source,
  and a year without a confirmed rate is refused; the tax year is the calendar
  year in which the fiscal year ends. Accounts the chart data marks as
  non-deductible or half-deductible and tax-free income are taken into account,
  and a general account's balance is asked about by account name. Rounding to
  the cent half up is a named assumption because the law states none.
  Prepayments are the balance on `8900`, and the proposed entry uses the second
  chart edition's accounts `2761` and `1751`. A tax entry booked by hand is not
  booked a second time; the run compares and reports the difference. On the
  first chart edition, or with `not_computed`, the tax can be given as a
  correction and the statements say the program did not compute it. The
  program does not decide group contribution, basket-sourced income,
  participation exemption, or the tax return itself.
- The financial statements show the previous fiscal year's figure beside every
  row and subtotal. A sealed previous year's figures are computed from the
  ledger in the current layout (and reported as reclassified when that year was
  sealed with an earlier layout); in the first financial statements with
  aggountant the previous year's adopted rows are given in the input and
  checked against the opening balances, or the first fiscal year is stated
  explicitly. The comparison is part of the approved and archived statements.
  A dry run missing the needed comparison still shows every other blocker, the
  warnings and the current year's draft statements without a comparison column,
  marked `comparison_missing` with the blocker `comparison-required`; start
  still refuses it and no statements without a comparison can be approved.
  Declaring the first fiscal year while opening balances carry an earlier
  year's result or retained earnings warns with
  `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT` naming the account without blocking; an
  opening voucher dated the last day before the first year warns with
  `CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY`, while earlier activity beyond that
  opening balance refuses the declaration. Entered previous-year rows are
  compared with the opening balances also when the opening voucher is dated in
  the closing year, and an "of which" row without its parent or larger than its
  parent is refused. When neither earlier activity nor an opening voucher in
  the closing year exists, an entered comparison still checks its own rows,
  balance and result and records that the opening cross-check was unavailable;
  a sealed previous year whose figures cannot be shown in the current layout is
  given as entered rows instead, and the dry run names that remedy in
  `comparison-required`.
- Negative equity and unfiled VAT periods are warnings in the dry run and at
  the gates; they do not stop the close. Only one year-end run may be open
  for a fiscal year, and a new run after a rejected one reuses the posting
  dates of already sealed adjustments.
- Corrections are given when the run starts. The run records them before the
  adjusting entries are approved, and only the run's own entries are
  attributed to the closing year. A voucher you record yourself in a period
  of the next year shows in the next year's result.
- A draft of the financial statements is available (`close-year document
  show`) before the run or during it. It has the statements with the previous
  year's figures and explanations, and a list of everything missing before
  signing. `close-year document update` records interview evidence for the
  draft only: it does not change approvals or produce the signed document.
  The interview supports private Finnish limited companies using small- or
  micro-company rules for fiscal years starting on or after January 1, 2025.
  The program works out the size class from the figures. If the fiscal year is
  not 12 months and the class depends on how its turnover is compared with the
  yearly limit, the program does not choose a class for you.
  It does not cover consolidated statements, mandatory management reports,
  fair valuation, derivatives or mandatory digital disclosures. Unresolved
  due-date splits are listed in the draft; the interview cannot supply them.
  The program checks the figures in an answer against the books when the books
  hold them. Otherwise the note rests on your wording and your source.
  The official financial statements, filing with the trade register and tax
  return are done outside aggountant.

## Company home and setup

- There is no backup command. A backup is an ordinary copy of the directory
  (`export journal` is a read-only view for other tools, not a backup).
  Restoring an older copy cannot recover filings missing from that copy,
  and `file-vat status` may report `not_filed` without asking the authority.
  Before filing from a restored home, check any later sends
  against newer records and the authority's service:
  [Back up and restore your books](../tasks/back-up-and-restore.md#restore-a-backup).
- Importing several years of history is not ready. The setup starts from
  opening balances, and the old system's history is kept as an archive:
  [Move your books from another program](../start/move-from-another-program.md)
  (`historical-import`).
- [Upgrading the home](../tasks/upgrade.md) does not fix or replace a file it
  left as it was. If aggountant brings no VAT roles or settlement roles for
  the home's chart of accounts, the upgrade cannot add them either
  (`unavailable`). Do not copy files by hand; ask for help in the project's
  [issue tracker](https://github.com/aggountant/aggountant/issues).
- A company's own chart of accounts cannot be imported. The books use the
  default chart, and the old system's accounts are mapped onto it in the
  opening voucher (`sie4-chart-import`).
- A test-environment variable can mark a return as filed.
  `AGGOUNTANT_BROKER_SCRIPT` is meant only for testing the program. If it is
  set, `file-vat` can mark a period as filed even though nothing was sent.
  Such output carries the field `test_seam`. Make sure the variable is not
  set when you file a real return.

## Export to other tools

[Export the books to hledger](../tasks/export-journal.md) tells how the
export is done. Its limits:

- The export writes only an hledger journal. There is no Beancount format.
- One export covers a month, a quarter or a fiscal year, but never more than
  one fiscal year. Do not join separate exports as they are, even for months
  or quarters within the same fiscal year: the later file's opening balances
  already reflect earlier transactions. If you need one file for several
  months, export the whole quarter or fiscal year at once.
- The file follows the reports' view. An adjustment the year-end close
  attributes to the previous fiscal year shows on that year's last day, and
  its own posting date is in the tag `sealed_posting_date`.
- Account names come from the chart of accounts in use. hledger separates
  subaccounts with a colon, so a colon in a name is a full stop in the file
  (`3300 Myynti, vienti EU.n ulkopuolelle`). Line breaks and tabs in a
  description become spaces and semicolons commas, because hledger would
  start a comment at them. The original text is in the sealed voucher.
- Sealed vouchers are included even when their period is not closed yet, as
  in the monthly report. The period's state does not show in the file.
- Euro vouchers only. An export with another currency is refused, as in the
  reports.

## See also

- [Is aggountant for you?](../start/is-it-for-you.md)
- [When something goes wrong](../troubleshooting.md)
