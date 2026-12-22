# Hourly cash wage calculation

`payroll compute` reads JSON from stdin and the company's active chart and
fiscal calendar. It produces a calculation and ordinary `voucher validate` /
`voucher seal` envelopes; it does not open the employee store, write a payroll
record, seal a voucher, pay an employee, or send an authority report. Previews
have no effect on a future calculation. `run-payroll start` and legacy
recalculation refuse: the legacy input cannot supply a policy-specific TyEL
percentage, and the placeholder table is no longer bundled.

## Verified example

Esimerkki Oy, 20 hours at €25 plus the stated 100% Sunday premium, payable
January 8, 2027: gross €1,000.00; withholding €125.00; employee TyEL €73.00;
employee unemployment insurance €7.40; net €794.60. Employer health insurance
€18.70; estimates: total TyEL €252.00 (employer share €179.00), employer
unemployment insurance €2.60, accident insurance €5.00; estimated total cost
€1,205.30. The accrual on December 31 and its reversal on January 8 are both
€1,205.30. The two envelopes validate and seal in a practice home; the accrual
account's debits and credits net to zero. Without the premium the net is
€397.30. With €400 of card room, the withholding is €50.00 + €210.00.

The earnings payment report lines are 201 €500.00, 221 €500.00, 402 €125.00,
413 €73.00 and 414 €7.40, due January 13. The January separate report has 102
€18.70, due February 5. The monthly OmaVero amount is €143.70, due February 12.
Insurer invoices determine their own amounts and due dates; no live payment or
filing was attempted.

The local CI gate passed on stable and MSRV 1.89.0, including the user-guide
practice month. Focused integration tests cover the published help example,
exact voucher postings, the custom fiscal year, withholding rounding,
unknown totals, unsupported cases and the retired-rate guard. The independent
source recomputation and the review decisions are in [review.md](review.md) and
[assessment.md](assessment.md). The model performance receipt
`2026-12-22-llm-review-hourly-wage-calculation` was verified for both calls.

## Sources checked on December 22, 2026

- Employee TyEL: [1020/2025](https://www.finlex.fi/fi/lainsaadanto/saadoskokoelma/2025/1020),
  issued November 17, 2025, and [1054/2026](https://www.finlex.fi/fi/lainsaadanto/saadoskokoelma/2026/1054),
  issued November 19, 2026, §1 of each: 7.30% in both years.
- Health contribution and daily allowance note: [1026/2025](https://www.finlex.fi/fi/lainsaadanto/2025/1026),
  issued November 20, 2025, and [1044/2026](https://www.finlex.fi/fi/lainsaadanto/2026/1044),
  issued November 19, 2026, §§2–4: 1.91%/1.87% employer, 0.88%/0.82%
  employee daily allowance where applicable. The calculation does not deduct
  the latter again or infer annual income from one payment.
- Unemployment insurance: [1111/2025](https://www.finlex.fi/fi/lainsaadanto/saadoskokoelma/2025/1111),
  issued December 5, 2025, and [1232/2026](https://www.finlex.fi/fi/lainsaadanto/saadoskokoelma/2026/1232),
  issued December 11, 2026, §18: employee 0.89%/0.74%; employer's lower
  rate 0.31%/0.26% up to €2,509,500/€2,568,000. The
  [Employment Fund](https://www.tyollisyysrahasto.fi/tyottomyysvakuusmaksut/tyottomyysvakuutusmaksun-maksaminen/)
  confirms billing thresholds €1,500/€1,600 and that employees are withheld from
  even below those employer thresholds. That below-threshold accounting case
  is refused rather than treated as a lower-bracket invoice.
- Withholding: [673/2024](https://www.finlex.fi/fi/lainsaadanto/saadoskokoelma/2024/673),
  issued November 28, 2024, §§3–4 (60% only when no card or prior-year rate
  applies; split the basis at the card ceiling), and the [Tax Administration's
  withholding instructions](https://www.vero.fi/syventavat-vero-ohjeet/ohje-hakusivu/48735/),
  section 4.1.1 (round the final withholding to cents).
- Reporting and dates: [Incomes Register reporting method 2](https://www.vero.fi/tulorekisteri/yritykset-ja-organisaatiot/yksityiskohtaiset-tulorekisterin-ohjeet/63749/),
  [deduction income types](https://www.vero.fi/tulorekisteri/yritykset-ja-organisaatiot/suorituksen-maksajat/palkkatiedot/palkkojen-tulolajit/negatiiviset-luvut/),
  [employer separate report](https://www.vero.fi/tulorekisteri/yritykset-ja-organisaatiot/yksityiskohtaiset-tulorekisterin-ohjeet/63595/), and
  [Tax Administration instructions for reporting and paying employer contributions](https://www.vero.fi/yritykset-ja-yhteisot/verot-ja-maksut/yritys_tyonantajana/nain-ilmoitat-palkat-ja-tyonantajasuoritukset/).

## Decisions for later review

- One earnings month and one wage payment for the employer that payment
  month. Refuse multiple payments rather than pass a per-payment rounded
  health contribution off as the month's sum. Support the ordinary billable
  unemployment band only, and use actual insurance invoices for reconciliation.
- Require ages 19–62 throughout and gross of at least €100. This deliberately
  refuses the contribution-age edges, low-gross TyEL coverage cases, and cases
  whose eligibility would need more facts. YEL, part-ownership, benefits in kind,
  distraint, holiday compensation, group life insurance, temporary employers,
  earlier-year-card fallback, and non-monthly tax periods are not computed.
- Use the existing cent rounding, bank calendar, fiscal calendar, and draft
  model. Allocate a withholding display rounding difference to the additional
  band, so the two displayed amounts equal the one legally rounded total.
  Reuse the current chart rather than add role storage: the caller chooses the
  account roles and the allocator validates IDs and kinds against the active
  chart. No new store, payment workflow, or filing schema.
- Missing accident rate means no cost total and no vouchers, not €0. An absent
  year's prior totals means the updated year's totals are explicitly unavailable;
  the tax-card counter is a separately required input for a valid card. The
  presentation is not a designed employee payslip and the prototypes are unchanged.
- The parent chose to stop new approvals and further effects for persisted
  legacy payroll batches with unconfirmed rates. Read and reject remain
  available. Inspect and reconcile any earlier effects before replacing a run.
  No default was taken. An entered non-bank-day payment date is warned about,
  not changed: the input is when funds become available, not a due-date rule.
