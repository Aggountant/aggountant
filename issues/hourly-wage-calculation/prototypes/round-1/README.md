# Round 1: the payslip for an hourly employee

One fixed payslip template ships with aggountant. The program computes the
figures and an agent places them. This round asks what the payslip leads with,
how it explains the deductions, and how much of the employer's own cost it
shows. The employee reads it on a phone, prints it on A4 and keeps it for years.

Open `index.html` in a browser; it is one self-contained file. Switch direction
with the picker or keys `1`–`3` and `←`/`→`. "Tilanne" changes the example,
"Teema" the colours, and "Tulosta" prints the payslip without the prototype's
controls. The address keeps the choice (`?v=2&s=4&theme=dark`).

## Directions

| # | Direction | Leads with | Deductions explained | Employer's own cost | When it wins | Its cost |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | Maksu | The net pay and its date, in large type | In words: what each one is and why | Not shown, only mentioned | Read on a phone by someone who is not used to payslips | The year is a separate block, so comparing this payment with the year takes a second look; the sentences repeat every month |
| 2 | Laskelma | The calculation, as one numbered ledger | By formula, with the year beside each deduction | In full, line by line, with estimates marked | A tax or pension question years later, or a check by an accountant | On a phone the net pay is not on the first screen; estimates stay on a filed document although the real cost changes |
| 3 | Tunnit | The hours, in a calendar of the month | By recipient: who gets the money | Beside the employee's share, per recipient | Hours vary and the usual question is "are my hours right?" | Needs hours per day, which the command does not take; longest page and smallest print, and a heavy month runs to a second page; the recipients are less familiar than the names of the deductions |

All three carry the same facts about the employer, employee, period, payment,
tax card and year.

## Recommendation

**Maksu.** It answers the first question, how much and when, on the first
phone screen, and still shows every formula needed to check the pay. It leaves
out the employer's costs on purpose: the employee needs them for nothing, and
the TyEL, unemployment and accident shares are estimates that would age badly
in a filed document. They belong in the command's output for the employer.

If the payslip should mainly serve the archive, choose Laskelma. I would not
choose Tunnit unless daily hours are going to be recorded anyway.

## Examples

| `s` | Example | Gross | Withholding | TyEL | Unemployment | Net |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | The issue's December example, paid 8.1.2027 | 1 000.00 | 125.00 | 73.00 | 7.40 | 794.60 |
| 2 | The same without the supplement | 500.00 | 62.50 | 36.50 | 3.70 | 397.30 |
| 3 | 400.00 left under the income ceiling | 1 000.00 | 50.00 + 210.00 | 73.00 | 7.40 | 659.60 |
| 4 | Last wage with 9 % holiday compensation | 907.50 | 113.44 | 66.25 | 6.72 | 721.09 |
| 5 | June payment, the year's sixth | 1 750.00 | 218.75 | 127.75 | 12.95 | 1 390.55 |

Every example shows the year's totals. They follow the payment date, so
December work paid in January belongs to 2027. The harness rounds each amount
half up to the cent; that is an assumption, not a checked rule. The accident
insurance percentage (0.70 %) is invented. The 2027 rates agree with the Tax
Administration's table [4].

## Required content

The Employment Contracts Act 2:16 requires a statement of the amount of the pay
and how it was determined [1]. The occupational safety authority lists what that
means in practice [2]:

| Required | On the payslip |
| --- | --- |
| Employer's details | Name, Business ID, address, contact for questions |
| Employee's details | Name and the employer's own employee number |
| Period the pay covers | Palkkakausi |
| Payment date | Maksupäivä |
| Basic pay, with hours for hourly pay | Hours × hourly rate |
| Supplements, Sunday, additional and overtime compensation | One line each: hours × rate × percentage |
| Benefits in kind | None: the command refuses them |
| Withholding | Split at the income ceiling when it is crossed |
| Employee's pension and unemployment insurance contributions | One line each, with the percentage |
| Health insurance daily allowance contribution | Stated as included in the withholding |
| Other deductions | None: the command refuses distraint |

Holiday compensation needs its own statement of amount and basis (Annual
Holidays Act, section 28) [3]. The line shows the percentage, the pay it is
counted from and the period. The 9 % is the statutory rate for this example: an
employment under a year, with work on fewer than 14 days a month. The basis
includes the Sunday supplement but would exclude an overtime supplement.

Not required, but added because a later question needs them: the tax card used
and what is left of its ceiling, the pension insurer, the dates of the
employment, and the year's totals. The pension provider investigates missing
earnings only for the six previous years; for older ones the employee needs
written evidence such as payslips [5].

**No identity code.** The page shows the name and an employee number chosen by
the employer. The Data Protection Act, section 29, says an identity code must
not be entered unnecessarily in printed documents [6]. The name, employer and
period identify the payment here, and the command takes no identity code.
The page also shows no bank account number, for the same reason.

## Facts each field needs

"Issue" means the issue already lists the figure in the command's output or
input. "New" means a decision is needed before the template can be filled.

| Field | Source |
| --- | --- |
| Period, payment date | Issue |
| Pay lines: name, hours, rate, percentage, amount | Issue; the caller names the supplement |
| Gross, net | Issue |
| Withholding parts: percentage, base, amount | Issue, as separate parts so that the ceiling can be explained |
| Employee's TyEL and unemployment: percentage, base, amount | Issue |
| Tax card: percentages, ceiling, validity | Issue (input), repeated in the output |
| Ceiling left after this payment; whether it was crossed | New: derived from the input, returned by the command |
| Total deductions | New: returned by the command |
| Year's totals: gross, withholding, TyEL, unemployment, net, number of payments | New: the caller gives the totals before this payment, the command returns those after it |
| Holiday compensation: percentage, base, period | New: the issue excludes holiday pay, so example 4 cannot be computed yet |
| Employer's name, Business ID | Company's own details |
| Employer's address, contact; pension insurer | New: from the company's details or the caller |
| Employee's name, number; employment start and end | New: given to the template, not to the command, which takes only a label |
| Employer's contributions, estimate marks, total cost | Issue, except the total (Laskelma; Tunnit without the total) |
| Hours per day and which carry the supplement | New (Tunnit only) |

The agent should never add or subtract to fill the page: every number comes
from the command. That is why the totals above are listed as output.

## Decisions for the next step

1. Which direction to continue from.
2. Whether the command takes the year's earlier totals and returns the new ones.
   I recommend yes; otherwise the agent does the sums itself.
3. Whether the last wage is in the first release. Without holiday compensation
   in the command, that payslip cannot be produced.

## Checks

All 15 combinations were rendered in Chrome at 390 and 1440 px, light and dark:
no sideways scrolling, clipped text, console errors or network requests, and
the nets of examples 1–4 match the table. Every combination prints on one A4
page, black on white, from both themes. A heavier page (six pay lines, crossed
ceiling and last wage together) still fits one page in
Maksu and Laskelma but runs to a second in Tunnit. The picker's keys and clicks, the
example and theme choices and reloading were tried. Safari, Firefox and a paper
printer were not. The picker is verbatim from the `prototype` skill.

## Sources (read 22.12.2026)

1. [Employment Contracts Act 55/2001](https://www.finlex.fi/fi/lainsaadanto/2001/55), chapter 2, section 16; wording read from Finlex open data as originally enacted, not the consolidated text.
2. [Occupational safety authority: pay](https://www.tyosuojelu.fi/tyosuhde/palkka), "Palkkalaskelman sisältö".
3. [Annual Holidays Act 162/2005](https://www.finlex.fi/fi/lainsaadanto/2005/162), sections 12, 16, 17 and 28, also as originally enacted; the rates and the statement agree with the authority's current page on [holiday pay and compensation](https://tyosuojelu.fi/tyosuhde/vuosiloma/lomapalkka-ja-korvaus).
4. [Tax Administration: social insurance contributions](https://www.vero.fi/yritykset-ja-yhteisot/tietoa-yritysverotuksesta/yritys_tyonantajana/sosiaalivakuutusmaksut/): 2027 employee TyEL 7.30 % and unemployment 0.74 %; employer health insurance 1.87 %, average TyEL 17.10 %, unemployment 0.26 %.
5. [Tyoelake.fi: pension record](https://www.tyoelake.fi/tyoelakeote/).
6. [Data Protection Act 1050/2018](https://www.finlex.fi/fi/lainsaadanto/2018/1050), section 29, as originally enacted.
