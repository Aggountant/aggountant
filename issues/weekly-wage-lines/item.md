---
created: 2026-12-23
updated: 2026-12-23
type: feature
status: done
priority: high
related: ['@hourly-wage-calculation']
preparation: ready
lane: payroll
lane_seq: 20
closed: 2026-12-23
closed_by: agent
---

# Weekly wage lines in payroll compute

## Problem

Esimerkki Oy has agreed a weekly wage with an employee and pays it once a month. `payroll compute` accepts only hours times an hourly rate in whole cents. Deriving an hourly rate from the weekly wage changes the pay: 10 hours of a 37.5-hour week at 500.00 a week is 133.33, but at the rounded rate of 13.33 an hour it is 133.30. The payslip line would also show hours and a rate that were never agreed.

## Expected

A pay line can state a weekly wage: the number of whole weeks worked, the weekly wage, and for each partial week the hours worked and that week's agreed hours. The result shows the lines as agreed. Everything after the gross pay is computed as it is for an hourly wage.

## Scope

- A weekly line gives whole weeks x weekly wage as one pay line, and each partial week as its own line: weekly wage x hours worked / agreed hours of that week. The division is exact until the line's amount is rounded to cents.
- A line is either hourly or weekly. One calculation may contain both.
- The result says for each line what it is based on, so that a payslip can show weeks, weekly wage, hours worked and agreed hours without doing arithmetic. An hourly line keeps its present output fields.
- Income type 201, as for other time-rate pay.
- Existing hourly input gives the same result as before.
- Withholding, contributions, estimates, due dates, voucher proposals and all current refusals stay as they are. The one earnings month rule stays too: the caller states the weeks that belong to the period.

## Refusals

Named refusals, with no partial figures: a Sunday or holiday premium on a weekly line (it needs an agreed hourly basis, which this line does not have); a fraction of a week given as `weeks`; hours that reach or exceed the agreed hours of a partial week (state it as a whole week, and overtime is not computed); zero agreed hours; a line that produces no pay; more weeks than fit one earnings month; a line that mixes hourly and weekly fields.

## Not included

Sunday premium on weekly wage, overtime, deciding what the agreed weekly hours are, monthly wages, storing anything, changes to the payslip's appearance.

## Acceptance criteria

- [x] 3 weeks at 500.00 and 10 of 37.5 hours: lines 1 500.00 and 133.33, gross 1 633.33.
- [x] A partial week alone, whole weeks alone, two partial weeks with different agreed hours, and a weekly line next to an hourly line all compute.
- [x] The published hourly example gives an unchanged result.
- [x] Every refusal above names the field and what to do instead.
- [x] The proposed vouchers of a weekly wage earned in December and paid on 8 January validate and seal in a practice home and clear the accrual.
- [x] `--help`, the bundled skill and the guide (fi, en) show the weekly line.

## Resolution

### 2026-12-23T20:07:58Z · @agent

Weekly and mixed pay lines are implemented; the example matches independently calculated cents and its two vouchers validate, seal and clear the accrual in a practice home. Local CI and the bilingual guide gate passed. See result.md, review.md and assessment.md.
