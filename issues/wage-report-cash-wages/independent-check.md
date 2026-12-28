# Independent check of cash wage reporting

Second reading of the feature commit and its follow-up fix by a different model than the
finder in [review.md](review.md), which returned no candidates. Everything
here was read and tried directly; no other model was consulted. Synthetic
data only (Esimerkki Oy, 1234567-1), no authority endpoint, no real home.

## Outcome

Three defects fixed, each with a regression test or a guide change. Two
limitations recorded and left as they are. No finding leaves a wrong figure
reachable that was reachable before this check and is not now refused.

| # | Finding | Severity | Disposition |
| --- | --- | --- | --- |
| 1 | A voucher described as `Reverse wage payment voucher #N` that did not mirror voucher N was skipped as if absent. The month's separate report kept the old payment in the contribution base, and a replacement that kept the old voucher was allowed out. | Medium: a wrong total to the authority, reached by a mistyped amount in a correction voucher | Fixed ("refuse a wage reversal that is labelled but not exact"). Such a voucher refuses the report (`CASH_WAGE_VOUCHER_MISMATCH`) and the month (`MONTH_INCOMPLETE`), naming both vouchers. The label matches the whole number, so `#1` is not taken for `#10`. |
| 2 | When the sealed payment differed from the recomputed one (another calculation, or sealed without `report_employee_id`), the refusal repeated the ledger's advice to "use a new natural_key for a new voucher". Followed, that books the same wage twice. | Medium: the message steers toward a double entry in the books | Fixed ("do not advise a second seal for a payment sealed differently"). The refusal says to use the sealed input or the e-service and not to seal again. |
| 3 | The guide's numbered steps had the reader seal the vouchers (step 2) before the later section said `report_employee_id` must be in the input before sealing. Followed literally, the payment could not be reported by the program. The correction text did not say the corrected payment needs a new `pay_reference`, without which its seal is refused. | Medium for a first-time reader, no wrong figure | Fixed in the two `docs(payroll)` commits of this check, Finnish and English. |
| 4 | The `[cash-v1:…]` value in the payment voucher's description is an unsalted SHA-256. | Low | Not changed; described in the guide. See "The commitment" below. |
| 5 | A wage that was reported, then reversed in full and its report cancelled, leaves a month that can be filed neither as wages (no current report) nor as empty (a payroll voucher exists). | Low: refusal, e-service remains | Not changed. Not filed: no observed occurrence, and the result is a named refusal. |

## What was tried

**As a user, through the built binary in a fresh home:** `init`, `employee
add`, the Tulorekisteri profile, `payroll compute` with `report_employee_id`,
`voucher seal` of the accrual and the payment, `file-wage preview --cash`,
`file-wage start --cash`. Lines 201 500.00, 221 500.00, 402 125.00, 413 73.00,
414 7.40, due 2027-01-13, as the issue states. The run state and the preview
hold no identity code, name or tax-card data.

`file-wage approve`, `reconcile`, `correction` and `employer-report submit`
build only the production broker: the CLI has no scripted seam for the
Incomes Register (the `AGGOUNTANT_BROKER_SCRIPT` seam serves `file-vat`). They
were therefore driven through the process engine with the repository's mock
adapters, not through the binary. The steps from approval onward are thus
proven at the engine, and the CLI wiring above them only by the existing CLI
tests and by reading.

**Attempts to report something wrong or twice** (all in
`crates/process/tests/it/cash_wage_check.rs` unless noted):

| Attempt | Result |
| --- | --- |
| Voucher sealed from a different calculation (other tax percentage; other employee ID; no employee ID) | Refused, `CASH_WAGE_VOUCHER_MISMATCH`. Differences that reach neither the postings nor the reported lines (employee label, ages inside the supported range) pass, and change nothing that is sent. |
| Second payment to the same person on the same day | Refused, `CASH_WAGE_CORRECTION_REQUIRED`; its unreported voucher then keeps the month closed. The wording points at the existing run, which is misleading for a real second payment but sends nothing. |
| Payment corrected after acceptance: exact reversal, new payment, replacement | Month refuses between the reversal and the replacement, then gives the new base (250.00, contribution 4.68). |
| Same, with the reversal not exact or with words added to its description | Was accepted with the old total; now refused (finding 1). |
| Lost reply to a replacement | `CorrectionOutcomeUnknown`; the month refuses until it is settled. |
| Cancelled report in the month list; cancelled and not listed; its successor started but not sent; successor accepted | Refused, refused, refused, then the month computes from the successor only. Listing both is refused. |
| Report accepted in the e-service while the program's own waited (`complete-manual`) | Run shows accepted, no second send possible, month refuses because the content is not known locally. A user who files in the e-service and never records it can still approve the waiting run; only the guide guards that, as for travel reports. |
| Home restored from before the send | Same run and report reference; the scripted duplicate answer parks the run, one send, nothing accepted locally, month refuses. |
| Month report before the month has ended; before the last payment is reported | Refused, `MONTH_INCOMPLETE`. The month end is judged on the UTC date of the given timestamp, which is at most three hours stricter than Finnish time. |
| Payment sealed without the commitment in a month reported as empty or travel-only | Refused, `EMPLOYER_REPORT_PAYMENTS_CONFLICT`. |
| Travel allowances and a wage for the same person in the same month | Separate reports; the travel run is refused in the wage list and stays out of the base (1000.00, 18.70). |
| Lost reply, duplicate reference and rejection of the first report | Existing test `cash_recovery_never_redrives_on_loss_duplicate_or_rejection`, read and rerun: one send in each case. |

**Fields against the authority's documentation.** The wage income type table
on vero.fi was fetched and read: 201 time-rate pay, 221 Sunday work
compensation, 402 withholding, 413 and 414 the employee's pension and
unemployment contributions, all reported as positive amounts. The record's
structure (profession type and code, pension act code with provider code and
an arrangement number of at most 11 characters, payment date and pay period,
earnings period on the two income lines) was read against the bundled 2025
XSD. The 2027 application instructions cited in `result.md` were fetched and
searched: the five-digit TK10 class is required when the earner has
occupational accident insurance, pension selection 1 is the employee's
earnings-related pension insurance and covers the Employees Pensions Act,
the earnings period belongs to each income type, and the report is due on
the fifth calendar day after payment. Statistics Finland's classification is
the first entry of the occupation type list; the number 1 for it was taken
from that order, not from a code table.
The due date is the fifth day after payment
moved to the next working day; the separate report's contribution is one
rounding, half away from zero, of the month's 201 + 221 total at the rate of
the payment month.

**The commitment.** It is SHA-256 over a fixed prefix and the JSON of the
employee ID, payment date, earnings period and the five report lines. The pay
reference is bound by the natural key and the text beside it. No identity
code, name or tax card enters it, and an employee ID that is a valid identity
code is refused. Every input except the employee ID is in the voucher or can
be derived from it, so a reader of the ledger who knows or guesses an
employee ID (they are short labels) can confirm that a payment is that
employee's. The run state under `process/` already holds the same link in
clear text, so the value adds this only for someone given the ledger without
the run state. A salt would need a secret that survives with the home and
stays out of git; that is a design decision, not a fix, and it would make
every already sealed payment unreportable. The guide now says what the value
covers. A payment sealed without it is refused by name and its month cannot
be filed as empty (tested). The text adds 75 characters to the description;
readable, though it dominates a narrow journal column.

**Guide, Finnish and English, followed literally.** Findings 3 above. Also
added: a started report cannot be changed before sending, so the class and
pension details are checked in the preview. `scripts/check-user-guide.sh`
passes.

## Not proven

- The 2027 rates (employer health 1.87 %, employee shares) come from the rate
  table of the earlier wage issue and were not re-derived here.
- The 2027 schema edition is not in the repository; this check read only the
  bundled 2025 files. The first run's validation against the 2027 edition was
  not repeated.
- The 2027 application instructions were searched for the fields above, not
  read page by page, and the separate code-list document was not read. That
  no further field is mandatory for an ordinary TyEL wage rests on that
  search and on the schema.
- Nothing was sent anywhere, so the register's actual answers to a duplicate
  report reference, to a replacement and to a cancellation are as scripted.
- The CLI commands from `approve` onward for a cash report (see above).
