# Focused review: hourly wage calculation

Base `c6df0d6`; finder reviewed `10cf88e`. The independent verifier first
recomputed the examples from official sources, then inspected the implementation
and test assertions. Wrong results here could be a wrong wage, voucher or
manual authority report; independent calculation was required. Neither reviewer
ran builds or touched a company home.

| Role | Model | Call ID |
| --- | --- | --- |
| Finder | `gpt-6-astra` | `fab4fcde745e4228a05e650bacecbf80` |
| Independent verifier | `claude-fable-5-2` | `cec271b485de4d8fa8ceeb2e48890bc6` |

## F1 — Must fix: a saved legacy batch bypasses the start refusal

`crates/process/src/run_payroll.rs`, `answer_run_payroll`, `resume_run_payroll`,
`handle_payment_failure`. The finding survived inspection: an old batch has a
valid gate hash over placeholder amounts. Without a confirmed-edition check,
that hash authenticates the wrong amounts and the next step can seal a voucher.
The parent chose to stop new approvals and further legacy effects; inspection
and rejection remain available. No persisted state is rewritten. The regression
constructs a correctly bound batch using a synthetic retired edition and
checks that approval, resume and re-drive return `PAYROLL_RATES` without
appending an event or sealing a voucher.

## F2 — Should fix: test the amounts on the individual voucher legs

`crates/cli/tests/it/run_payroll_cli.rs`, `january_wage_and_both_vouchers_match_to_the_cent`
and `vouchers_follow_the_company_fiscal_year_not_the_payment_tax_year`. The
initial test proved balance and the accrual total but would not catch a swap of
liabilities. It now pins all account/side/amount triples and the four estimate
figures, and uses an earnings end different from the accrual posting date in the
non-calendar fiscal year test. The income-ceiling test also pins net €659.60.

## F3 — Should fix: flag a non-bank-day payment date

`crates/domain/src/hourly_pay.rs`, `compute`. Entering a nominal payday at
New Year can silently select the wrong rates and tax-card year if the wage
actually becomes available on the prior working day. The command now warns
without changing the supplied date. [Employment Contracts Act chapter 2 §15](https://www.finlex.fi/fi/lainsaadanto/2001/55)
separates the due-date rule from the actual payment date, which is the basis for
the [Incomes Register deadlines](https://www.vero.fi/tulorekisteri/yritykset-ja-organisaatiot/ilmoittamisen-maaraajat/).
The test verifies that the warning does not change the rate selection or dates.

## F4 — Should fix: make the accrual's holiday-pay exclusion visible

`docs/user/en/tasks/compute-hourly-pay.md` and the Finnish parallel page. The
year-end proposal does not include holiday-pay liability. The guide now says
so beside the accrual instructions; no holiday pay or holiday compensation
calculation was added.

## Independent calculation and residuals

The verifier read the Finlex texts 1054/2026, 1044/2026, 1232/2026, 1020/2025,
1026/2025, 1111/2025 and 673/2024, the Employment Fund payment guidance and
relevant Tax Administration/Incomes Register guidance. It independently got
€794.60 net in the main case, €397.30 without the premium, €260.00 withholding
and €659.60 net when €400 remains, and €318.10 net on December 31, 2026 with
no card or applicable prior-year percentage. The main accrual and release are
€1,205.30, with €267.00 credit for the insurers. It got January 13, February 5
and February 12, 2027 for the three obligations, matching the implementation.
No primary-source conflict with the synthetic example was found.

- The question whether 221 contains the premium is settled by the
  [Incomes Register mapping guidance](https://www.vero.fi/tulorekisteri/yritykset-ja-organisaatiot/suorituksen-maksajat/palkkatiedot/palkkojen-tulolajit/palkkalajien-kohdistaminen/):
  it separates Sunday/public-holiday increments (221) from base pay.
- The concern that Christmas or Midsummer Eve shifting could make a report
  late is contradicted by [Act 150/1930 §5](https://www.finlex.fi/fi/lainsaadanto/1930/150),
  which includes both eves in the deadline rule.
- No inference about the employer's group life insurance is attempted: a
  declared case refuses and the employer must establish its coverage facts.
  The €1,600 billing threshold is sourced to the [Employment Fund](https://www.tyollisyysrahasto.fi/tyottomyysvakuusmaksut/tyottomyysvakuutusmaksun-maksaminen/),
  not misattributed to the rate statute.

## Simplicity and coverage

The calculator reuses the established decimal rounding and statutory calendar,
chart selection, fiscal calendar and no-VAT voucher encoding. The legacy stop
checks the persisted rate edition at the effect entry points; it adds no
migration, recovery command or alternate calculation path. There is no new
payment/reporting machinery, payroll storage, designed payslip, or general
case handler. All external obligations are manual; no real records were used.

## PR #41 follow-up review

The finder reviewed `0285568..a0e4be1` and returned no candidates. The
independent verifier reviewed `0285568..4f56fa5` because a false match could
book a wage expense twice or leave a liability uncleared. Neither ran tests
or modified the branch. The local worker checked the new candidates with the
code, a disposable home and regressions; see [assessment.md](assessment.md).

| Role | Model | Call ID |
| --- | --- | --- |
| Finder | `gpt-6-astra` | `07c3c8027cd54950b809e26924c6730e` |
| Independent verifier | `claude-fable-5-2` | `eece22cc18a548c1bdaa040f3648e7db` |

### PR41-F1 — Must fix: a moved payday can duplicate an already booked expense

`crates/cli/src/payroll.rs`, `check_proposals`. After sealing the accrual for
January 8, 2027, recalculating the same reference for December 31, 2026
initially proposed a debit to each expense account, with no blocker. With
no cross-year dependency on that proposal the preview had not looked up the
accrual key. The corrected preview finds the sealed accrual even in the
same-year case and withholds the proposal without hiding the wage figures.

### PR41-F2 — Should fix: an out-of-order seal hides the still-missing accrual on recompute

`crates/cli/src/payroll.rs`, `check_proposals`. With both periods open, a
payment sealed through generic `voucher seal` without its accrual is an
exact replay on the next preview. The initial result said only that the
payment was already booked. The preview now also identifies the missing
accrual and asks the bookkeeper to reconcile both entries; it does not
suggest that sealing one of them again will resolve it.

### PR41-F3 — Limitation: separately correcting an accrual does not change its sealed request

`crates/ledger/src/lib.rs`, `VoucherProposalContext::check_seal`. Exact request
matching checks the identified voucher, not a balance after unrelated
postings. A compensating entry does not change that request. The guide and
skill now tell the bookkeeper to review any separate correction or reversal
before approving the payment. Do not infer this from account balances or add
a second correction model in payroll.

### PR41-F4 — Refuted as a regression: the preview does not require the writer's schema version

`crates/ledger/src/store/sqlite_fiscal.rs`, `open_read_only`. This is the
prior calendar reader's policy, not a new bypass. The new queries do not
need tables added after v7. A preview of a v7 home under a writer transaction
succeeds without migrating; the actual seal still runs the normal write checks.

The verifier found no path around the shared seal gate, past the exact-key
check for an accrual, or into legacy payroll dispatch. The dependency remains
advisory for generic `voucher seal` by design. The review did not recheck the
statutory rates or attempt a live payment or filing. Both call assessments
were logged under `2026-12-22-llm-review-hourly-wage-pr41-follow-up`.
