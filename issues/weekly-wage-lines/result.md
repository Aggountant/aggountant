# Weekly wage lines in payroll compute

A weekly input line takes a whole-week count (`weeks`), the agreed weekly
wage (`weekly_eur`) and, if needed, a list of partial weeks with the worked and
agreed hours for each. `pay_lines` gives one line for the whole weeks, if any,
and one for each partial week, all as income type 201. Each shows its basis
without an invented hourly rate. The same calculation can include separate
hourly lines. The published hourly example and its output fields are unchanged.
The existing calculation takes over at gross pay; rates, deductions, employer
costs, deadlines, voucher construction and the legacy run were not changed.

## Verification

Recomputed the example independently with Python `Fraction` in integer cents,
rounding to the nearest cent (half up) where the existing calculation does:
three times 50,000 cents is 150,000 cents; 50,000 × 10 ÷ 37.5 is 40,000/3
cents, which rounds to 13,333 cents. The downstream figures use the existing
example inputs and the already bundled January 2027 rate edition; no new
regulatory assumptions were made.

| Item | Expected and observed |
| --- | ---: |
| Whole weeks | €1,500.00 |
| Partial week | €133.33 |
| Gross / income type 201 | €1,633.33 |
| Withholding | €204.17 |
| Employee TyEL | €119.23 |
| Employee unemployment insurance | €12.09 |
| Net | €1,297.84 |
| Employer health contribution | €30.54 |
| Estimated employer TyEL share | €292.37 |
| Estimated employer unemployment insurance | €4.25 |
| Estimated accident insurance | €8.17 |
| Estimated total employer cost | €1,968.66 |

Ran the built binary against a freshly initialized practice home with
`crates/cli/data/weekly-pay-example.json` (Esimerkki Oy). Validated and sealed
both `{draft,natural_key}` envelopes in order. `voucher verify` found two
vouchers. `voucher show` confirmed a €1,968.66 credit to the accrual account on
December 31, 2026 and a €1,968.66 debit on January 8, 2027: zero net outstanding
on the accrual account. The payment voucher's net, withholding, health and
insurance credits were €1,297.84, €204.17, €30.54 and €436.11. No live books,
banks or authorities were contacted.

The payroll CLI regressions exercise the published hourly and weekly examples,
whole weeks only, a partial week only, two different agreed hours in a mixed
hourly/weekly calculation, the half-cent case and independent per-line rounding,
plus each specified refusal with no amounts on stdout. They also cover five
completed workweeks in December, the shared six-slot ceiling for December and
the shorter limit for a 28-day February. They also validate, seal
and read back the example vouchers. The command's help and bundled
`tuntipalkka` skill were checked with the built binary. Both guide languages
provide the weekly example and say where the agreed hours come from. The
standalone `bash scripts/check-user-guide.sh` passed the 41 page pairs, site
build and practice month against the built binary. `scripts/ci-local.sh`
passed formatting, clippy, cargo-deny, builds and tests on stable and Rust
1.89.0, and the guide gate. The first run crossed the review fix and paired
updated tests with an older Rust 1.89 binary. Two subsequent runs hit the
unchanged Tulorekisteri mock's 100 ms timeout test. The complete rerun with
`RUST_TEST_THREADS=1` passed both toolchains without skipping any gate.

The focused [review](review.md) and [assessment](assessment.md) are stored
beside this issue. Model-performance receipt
`2026-12-23-llm-review-weekly-wage-lines` was verified for all four calls.

## Decisions for later review

- Kept the suggested JSON shape. `weeks: "0"` explicitly means no full weeks;
  omit `partial_weeks` if there are none. No discriminator is required on the
  existing hourly input. The strict input parser keeps the line index and
  diagnostic rather than falling through an untagged enum. Weekly output uses
  distinct flat fields for whole and partial weeks; hourly fields stay as they
  were. No change to the voucher format or natural keys.
- The parent chose to count a workweek as whole if all its agreed hours were
  worked in the earnings month, even if a day off is in the next month. The
  limit is the maximum number of workweeks the month can intersect (five or
  six depending on month length), shared across all weekly lines. The caller
  confirms the actual weeks and agreed hours; the calculation does not choose
  the workweek's start day. No default was taken.
- Retained one gross-to-voucher path and the existing cent rounding helper.
  If a week is paid in two months, compare both shares before paying because
  the cents are rounded separately. The proposed vouchers are now
  described as `Palkka` and `Palkan jaksotus` for hourly and weekly pay alike. A
  sealed description is permanent, and no released build has proposed the old
  wording, so no sealed request can fail to match. There is no separate payroll workflow, overtime or weekly
  premium engine.
