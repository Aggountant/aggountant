# Calculate an hourly or weekly wage

Use `payroll compute` to check one Finnish TyEL employee's hourly or weekly cash wage.
It does not save the calculation, seal the vouchers, pay the employee or
send anything to the Incomes Register.

## Before you start

- Confirm the agreed wage and the contractual payday. For hourly pay, confirm
  the hours, rate and any Sunday or public-holiday premium. The command does
  not decide which premium is owed.
- Obtain the payment-year tax card and the earnings already counted against
  that card by this payer. If there is no card, confirm that no previous-year
  percentage applies before using the explicit no-card option (60%).
- Check the policy's total TyEL percentage with the insurer, not a national
  average. Confirm accident insurance coverage and the rate, the employer's
  estimated annual unemployment-insurable payroll, and whether the employee's
  annual income reaches the daily allowance contribution threshold. The
  daily allowance contribution is not another deduction from net pay.

## When the wage is agreed per week

Use a weekly line if you agreed a wage per week, even if you pay it once a
month. Do not divide the weekly wage into an hourly rate. Give the number of
whole weeks in `weeks` without leading zeros and the rate in `weekly_eur`. A
partial week is paid as the weekly wage × hours worked ÷ the agreed hours of
that week: give the hours in `hours` and the divisor in `agreed_hours`. The
divisor is normally that week's agreed hours; if the employment agreement or
its application sets another divisor for a partial week, give that divisor in
`agreed_hours`. The program does not decide the agreed hours.

Give in `hours` all hours the weekly wage is paid for. Paid absence, such as a
midweek public holiday, paid sick leave and annual leave, is entered in the
hours too, because the weekly wage is paid for that time as well. Giving only
the hours actually worked underpays without a warning. For example, Esimerkki
Oy can replace `lines` in the help example with:

```json
[{"weeks":"3","weekly_eur":"500.00","partial_weeks":[{"hours":"10","agreed_hours":"37.5"}]}]
```

Set `earnings_start` and `earnings_end` to cover the work being paid. Include
only weeks earned in that one earnings month. Count a week as whole if all its
agreed hours, including paid absence, fall in the month, even if a day off
falls in another month. If the week's agreed hours, including paid absence,
fall across two months, enter the week as a partial week in each month with the
hours belonging to that month (absence hours belong to the month containing the
absence dates); it is not a whole week in either month. Use `"weeks":"0"` if
there are no whole weeks, and omit
`partial_weeks` if there are no partial weeks. If you pay a week in two months,
compare the two shares with the agreed weekly wage before paying: rounding each
share can leave a one-cent difference. The number of weeks is limited to
the calendar weeks, Monday to Sunday, that the earnings period touches: five in
December 2026. A one-day period cannot hold a whole week. The output shows €1,500.00 for the three
whole weeks and €133.33 for the partial week, with the agreed rate and hours,
under income type 201. Hourly lines may be included in the same calculation
but must be separate. Weekly lines do not calculate Sunday or public-holiday
premiums or overtime; if those are due, have payroll calculate them on the
agreed basis.

## Calculate, then check and act

```sh
aggountant payroll compute --help
aggountant --json chart list
aggountant --json payroll compute < hourly-pay.json
```

Use the help's JSON example as a starting point, not as insurance or account
advice. Confirm this is the employer's only wage payment in the month before
setting `only_payment_in_month`. Select the expense and liability accounts
from your active chart and check the returned account IDs and names. Use
an opaque employee label and a unique, non-personal payment reference. Do not
include a personal identity code or bank account. Keep the input and output
in protected payroll records, out of git and shared logs.

Decide now whether aggountant will file the earnings payment report. If it
will, add `report_employee_id` to the input before you calculate: the payment
voucher sealed in step 2 then carries the check value that ties the report to
it. A payment sealed without it cannot be reported by aggountant afterwards;
its report is then given in the e-service. The ID must already name an
employee in the company home's employee register: `payroll compute` refuses an
unknown ID with `EMPLOYEE_NOT_FOUND` before anything can be sealed. Add the
employee first, or leave the ID out and report the wage in the e-service. If
the input's `payslip.employee.name` differs from the stored employee name
(ignoring case and surrounding or repeated spaces), compute gives a warning
naming `payslip.employee.name` and showing the stored name. Check the warning
before sealing: a changed or shortened name can be right, but the ID in the
sealed payment voucher cannot be corrected later. See
[File the earnings payment report](#file-the-earnings-payment-report).

The result gives the pay lines, deductions, net pay, split withholding and
remaining tax-card ceiling. Supply the employee's earlier **payment-year**
totals at this employer to get the updated totals for the payslip. Use explicit
zeros only when verified; missing input leaves the year's totals unavailable.
The tax-card counter is separate: for a replacement card, use the earnings
counted under that card, not the whole year's total.

1. Check the calculation, pay the net amount by the payday and give the
   employee a payslip. To have the program write the payslip, add `--payslip`
   to the command and give the employer and employee facts as described under
   [The payslip for the employee](#the-payslip-for-the-employee). Recalculate
   if the actual payment date changes.
2. Review each JSON `calculation.voucher_proposals` item. Pass only
   `{draft, natural_key}` to `voucher validate`, then, after approval, to
   `voucher seal`. A cross-year payment names its accrual in
   `requires_accrual_natural_key`. When both are proposed, seal the accrual
   first. If it is refused, do not seal the payment voucher. If the matching
   accrual is already sealed, only the payment is proposed.

   If `calculation.voucher_blocker` is set, you still have the wage figures but
   no voucher proposals. If the accrual period is closed without the accrual,
   the payment cannot clear it; the bookkeeper decides how to record the
   expense. If the sealed accrual differs, reconcile it with the bookkeeper
   before recording payment; do not edit or duplicate the sealed voucher. This
   also applies if the payment date moves back into the accrual's fiscal year.
   If the accrual was separately corrected or reversed, review those entries
   before relying on a matching proposal. If the payment period itself is
   closed, ask how to record the payment. These
   are booking problems, not reasons to delay wages. An unknown accident rate
   also leaves the total employer cost unavailable.

   The accrual does not include holiday-pay liability; assess it separately.
   Reconcile the bank payment against the net-pay liability; don't post the
   salary expense again.
3. File the earnings payment report in the Incomes Register within five calendar
   days of payment. File the employer's separate report by the fifth of the
   following month. A deadline that falls on a non-working day moves to the
   next working day. [File the earnings payment report below](#file-the-earnings-payment-report)
   and [file the employer's separate report](file-employer-report.md). If the
   employer is registered and had no payments in the accrual month, check the
   separate report for that month too.
4. Check the amount and reference in OmaVero and pay withholding and the
   employer health contribution by the 12th of the following month under the
   monthly tax period. Pay TyEL, unemployment and accident insurance on their
   invoices' due dates. Compare the invoices with the estimated liabilities
   and book any difference. The command adjusts statutory deadlines that fall
   on non-working days; insurer invoice dates are not calculated.

## The payslip for the employee

`payroll compute --payslip` writes the employee's payslip from the same
calculation that proposes the vouchers. The payslip is one self-contained HTML
file in the Maksu layout: net pay and its date first, each deduction explained
in words, and the year's totals with it. The program sends nothing; you give
the file to the employee.

Add to the input's `payslip` part the employer's name, address and pension
insurer and the employee's name, employee number and employment start date
(and end date if the employment has ended). The Business ID and the contact
for questions are read from the home's profiles (`.aggountant/tulorekisteri.json`
and `vero-filing.json`) when they are not given; do not repeat them when the
home already knows them. Give `year_totals_before` and `daily_allowance_applies`,
because the payslip shows the year's totals and says whether the withholding
includes the daily allowance contribution. A missing fact is refused by its
field name. Do not give a personal identity code or bank account number: they
are refused and never shown on the payslip. Holiday compensation is still
outside the supported calculation, so its payslip is refused
(`HOLIDAY_PAY_UNSUPPORTED`) instead of being approximated.

The file is written into the company home's `payslips/` directory as
`<pay reference>-<calculation id>.html`. The directory is readable only by its
owner (0700) and has its own `.gitignore` keeping the files out of git; the
file is readable only by its owner (0600). The id is calculated from the
calculation's content and appears in both the file name and the payslip's
footer, so a corrected wage gets its own payslip under the same reference
instead of another one overwriting it. Open the file in a browser and print or
send it to the employee yourself; the program sends nothing.

## File the earnings payment report

If you plan to file through aggountant, set `report_employee_id` before sealing
any voucher: use the opaque employee record ID, not a name or personal identity
code. The ID must name a registered employee; see the warning and refusal
above. The payment voucher's description then ends in `[cash-v1:…]`, a check
value over that ID, the payment date, the pay period and the report lines. It
holds no name, identity code or tax card, but anyone who has the ledger and
knows or guesses the employee ID can tell that the payment is that
employee's. If the payment was already sealed without the ID, do not seal it
again: give that report in the e-service. Reuse the same calculation input for
the report. The agent checks that
the computed payment matches the sealed voucher. It does not retype amounts.

Confirm the payment date and that this supported wage covers all wages to
report for the employee on that payday. Give the five-digit Incomes Register
TK10 occupational class, the TyEL provider code and policy number, and the
reporting contact. You need the [Tulorekisteri connection](report-travel-allowances.md#set-up-reporting-once).
Use the e-service if other insurance details are required (for example with
more than one accident insurance policy).

Check the payment date, pay period, insurance and income types in the preview
before approving the send. For a cash wage, the preview shows the stored
employee name beside the employee ID: check that it is the right person. The
name is read from the employee register when the preview or a correction
preview is shown; it is not written into the ledger, the run state or the
report. Replacement and cancellation previews show it the same way. If the
reply is lost, the agent checks the status without resending. The e-service
remains an alternative, but do not file the same report both ways. If you use
the e-service, take the amounts and income types from the calculation and add
identifiers and insurance details there.

<details>
<summary>Commands the agent runs</summary>

```sh
aggountant --json file-wage preview --cash --timestamp <timestamp> < cash.json
aggountant --json file-wage start --cash --timestamp <same-timestamp> < cash.json
aggountant --json file-wage approve <run> --record-hash-file <hash-file>
```

See `file-wage preview --help` for the JSON fields. Check the occupational
class and pension details in the preview, before `start`: a started report
cannot be changed, only sent and then corrected. Keep calculation input and
the approval file private and out of git and logs. The program reads the
personal identity code from the employee store. If an amount already reported
is wrong, first seal an exact reversal with the description `Reverse wage
payment voucher #N`, where `N` is the old payment voucher number, and then
seal the corrected payment, calculated with a new `pay_reference`. The
reversal has the old voucher's accounts and amounts with the sides swapped and
nothing else; a voucher with that description that differs from this stops
the report and the month's separate report (`CASH_WAGE_VOUCHER_MISMATCH`,
`MONTH_INCOMPLETE`). If the old payment required an accrual, reconcile
that with the bookkeeper too (describe its reversal as `Reverse wage accrual
voucher #N`). If the books cannot be corrected this way, ask the bookkeeper
and use the e-service. Put the payment reversal's number in `reversal_voucher`.
Use `file-wage correction` to replace the report (`--action replace --cash`). If you need to change the payment date, pay period, earner
or TyEL details, cancel the report and wait for confirmation before filing a
new one. Its `after_cancellation` field names the cancelled report's run.
Check the employer's separate report again after a correction.
</details>

## Supported cases

Payment dates in 2026 or 2027, one earnings month, cash pay of at least €100,
ages 19–62 throughout earning and payment, ordinary Finnish TyEL coverage
and ordinary Finnish tax withholding. If the employer has multiple wage
payments in the month, set `report_employee_id` and leave
`only_payment_in_month` false. The calculation's employer health contribution
and tax payment are then per-payment estimates. Use the month's separate
report to reconcile rounding in the books. The annual unemployment payroll
estimate must be above the billing threshold but within the ordinary
lower bracket. For cases outside these limits (including a previous-year tax
rate, missing card earnings counter, YEL, part-ownership, benefits in kind,
distraint, holiday compensation or group life insurance), use a payroll
service. The legacy `run-payroll` command refuses new calculations.
