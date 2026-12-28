# Weekly wage period cap and partial-week method

`payroll compute` now bounds weekly wage lines by the earnings period
`earnings_start..=earnings_end`, not by the calendar month of `earnings_end`.
The period's maximum week slots allow boundary weeks to count, while a single
day has no whole-week budget (it may still carry one partial week). A 2026-12-28
to 2026-12-31 period refuses `weeks: "6"`, a one-day period refuses `weeks: "1"`,
and a short period that touches weeks on both boundaries accepts what can have
been earned there.

A structurally invalid pay line is now carried from deserialization into
`compute` and refused with `INVALID_HOURLY_PAY`, naming `lines[i].<field>`: a
Sunday premium on a weekly line, mixed hourly and weekly fields, or missing
`weeks` or `weekly_eur`. `weeks` with leading zeros such as `"03"` is refused.
Unknown fields such as `holiday` still fail as `INVALID_INPUT`.

The user guide in Finnish and English, `payroll compute --help`, the root
`payroll` command help and the bundled `tuntipalkka` skill now state the
partial-week method (weekly wage × hours ÷ the divisor), that the agreement may
set another divisor in `agreed_hours`, that paid absence (midweek public
holiday, paid sick leave, annual leave) belongs in `hours`, and that a week
whose agreed hours fall over two months is a partial week in each month with
absence hours in the month of their dates. `CHANGELOG.md` records the change.

## Verification

- Domain unit tests cover whole and partial weekly lines, exact per-line
  rounding, the two-month shares summing to €500.00, the period cap including
  two completed boundary weeks and the one-day refusal, leading-zero weeks, and
  structural line dispatch.
- CLI regressions cover the published hourly and weekly examples with unchanged
  figures, the period cap against short and one-day periods, a week split over
  two months, a weekly wage earned and paid in the same fiscal year with only a
  payment voucher, weekly lines with explicit no-card withholding and missing
  tax card, structural refusals with `INVALID_HOURLY_PAY`, and every existing
  refusal and voucher path.
- `scripts/ci-local.sh` passed formatting, clippy, cargo-deny, builds and tests
  on stable and Rust 1.89.0, and the bilingual guide gate (41 page pairs, site
  build and practice month). The test run used `RUST_TEST_THREADS=1`.
- Focused review by GPT-6.3 Astra (`gpt-6-astra`) call
  `9079ad32681b4b03adabaecf0f5007b8` is in [review.md](review.md), with
  [assessment.md](assessment.md) and [assessment.json](assessment.json).
  Both confirmed findings were fixed in `fb354fe`; the model-performance
  receipt is `2026-12-28-llm-review-weekly-wage-period-cap`.

Not covered: no authority service or real company home was contacted; weekly
Sunday/holiday premiums, overtime, monthly wages and deciding the agreement's
divisor or agreed hours remain outside the command.

## Decisions for later review

- **Cap formula.** A period of N inclusive days allows
  `ceil((N + 6) / 7)` week slots, and the same ceiling bounds whole weeks,
  except that a one-day period allows zero whole weeks and one partial-week
  slot. Alternatives were `ceil((end - start) / 7)` for whole weeks or
  `floor(N / 7)`. The chosen bound follows the existing schedule-independent
  rule and keeps December's five- and six-week schedules and the two boundary
  weeks confirmed in review, while refusing a whole week on one day.
- **Leading-zero `weeks`.** `"03"` is refused rather than normalised. The
  alternative was to echo `"3"`; refusing keeps the input canonical and avoids
  showing a different week string on the payslip line.
- **Structural errors inside the domain.** Invalid line dispatch is represented
  as a `PayInput::Invalid` value produced by the strict line reader and refused
  by `compute` with `INVALID_HOURLY_PAY`. The alternative was to match
  deserialization strings in the CLI; keeping the code and field in the domain
  leaves unknown fields as `INVALID_INPUT` and structural mistakes as
  `INVALID_HOURLY_PAY`.
- **Other divisor and paid absence.** `agreed_hours` is documented as the
  agreement's divisor (normally that week's agreed hours), and paid absence is
  entered in `hours`; no new field or absence type was added. The alternative
  was a separate divisor or absence schema, which this issue does not need and
  would change the input contract without changing the calculation.
