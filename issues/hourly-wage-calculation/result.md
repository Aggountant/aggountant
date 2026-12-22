# Hourly cash wage calculation

`payroll compute` reads JSON from stdin, the active chart and the fiscal
store. It calculates the wage and checks the proposed vouchers without opening
or migrating the employee or fiscal store for writes. Pass the `draft` and
`natural_key` from each usable proposal to `voucher validate` and `voucher seal`;
`requires_accrual_natural_key` names the cross-year dependency, not a seal input.
The calculation does not write a payroll record, seal a voucher, pay an employee,
or send an authority report. `run-payroll start` and legacy recalculation
refuse: the legacy input cannot supply a policy-specific TyEL percentage, and
the placeholder table is no longer bundled.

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

## PR #41 follow-up: disposable-home binary check

Built `aggountant` and ran these commands with `--home` pointing at a fresh
practice home per row and `--json` enabled. The input file was
`crates/cli/data/hourly-pay-example.json` (Esimerkki Oy). Each compute exited 0.

- Compute: `payroll compute < "$example"`; for the changed estimate,
  `jq '.accident_insurance_percent="1.00"' "$example" | … payroll compute`.
- When the scenario called for an accrual, piped
  `jq '.calculation.voucher_proposals[0] | {draft,natural_key}'` to `voucher seal`.
- To close December: `run start close-period --period 2026-12`, then
  `run answer --run-id "$id" --gate ApproveClose --answer approve`.
- Ran `voucher verify` after the preview to count what was actually in the books.

| State at compute | Net | Employer cost estimate | Proposals or blocker | Vouchers in books |
| --- | ---: | ---: | --- | ---: |
| Both periods open | €794.60 | €1,205.30 | Accrual and payment; payment requires `hourly-pay:example-2027-01:accrual` | 0 |
| December sealed, no accrual | €794.60 | €1,205.30 | None: `PERIOD_SEALED` names the missing accrual; bookkeeper decides how to record the expense | 0 |
| Matching accrual sealed before December closed | €794.60 | €1,205.30 | Payment only, with the same accrual key | 1 |
| December accrual sealed at 0.50%, recalculated at 1.00% | €794.60 | €1,210.30 | None: `IDEMPOTENCY_KEY_REUSE` names the differing accrual; reconcile it before recording payment | 1 |
| Accrual sealed, then payment date moved back to December 31 with a confirmed no-card case | €318.10 | €1,206.20 | None: `PAYROLL_ACCRUAL_ALREADY_SEALED` prevents a second expense | 1 |

Tests also exercise closing and legacy-quarter gates, the payment month
(including the same-year case), same-key payment replay, a v7 fiscal schema
under an active writer, valid shared liability accounts, the bilingual
`explain` lookup and the two saved legacy gate states. For a wage paid in
May 2027 the separate-report date rolls from Saturday, June 5 to Monday,
June 7, matching the Tax Administration's guidance linked below. The
filing-only `file-wage employer-report` display is unchanged. The final
`scripts/ci-local.sh` passed formatting, clippy, cargo-deny, builds and tests
on stable and Rust 1.89.0, and the user-guide check. The independent reviewer
found the moved-payday case and the initial preview's failure to identify an
accrual missing after an out-of-order seal. Both are fixed and assessed in
[assessment.md](assessment.md). Model-performance receipt
`2026-12-22-llm-review-hourly-wage-pr41-follow-up` was verified for both calls.
No statutory amounts were changed or rechecked in this follow-up, and nothing
was sent to a bank or authority.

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
  Reuse the active chart and its VAT roles, not a second role store or default
  account numbers. Verify all accounts, even an unused accrual role, and return
  their IDs and names. Refuse VAT roles, a single account for wages and pension
  expense, and net pay mixed with authority or insurer liabilities. The chart
  may intentionally combine withholding and health contribution or use general
  accruals for insurance; the payment voucher can clear the wage accrual and
  establish an insurer liability on that same account. Leave those choices
  visible to the bookkeeper rather than inventing chart-specific rules.
- Reuse the bare-seal key and period decision from Ledger. Require the exact
  sealed request for an accrual match; matching only the total could hide a
  difference in postings. If either required voucher cannot be sealed, withhold
  the pair instead of inviting a partial booking. The dependency is preview
  metadata, not a new voucher format or a dependency engine in generic sealing.
  The actual seal can still refuse, so do not seal the payment if the accrual
  fails. No new store, payment workflow, or filing schema.
- Missing accident rate means no cost total and no vouchers, not €0. An absent
  year's prior totals means the updated year's totals are explicitly unavailable;
  the tax-card counter is a separately required input for a valid card. The
  presentation is not a designed employee payslip; that is separate work.
- The parent chose to stop new approvals and further effects for persisted
  legacy payroll batches with unconfirmed rates. Read and reject remain
  available; rejection only answers a waiting gate and requires no broker.
  An approved run cannot be safely marked rejected: inspect and reconcile any
  earlier effects before replacing it. The tests now construct saved state and
  use the shipped resolver instead of exercising unavailable dispatch paths.
  No default was taken. An entered non-bank-day payment date is warned about,
  not changed: the input is when funds become available, not a due-date rule.
