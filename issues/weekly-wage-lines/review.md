# Focused review: weekly wage lines

Reviewed implementation `2ebb868` against its parent. The independent pass
was warranted because a wrong gross can produce both a wrong payment and
wrong voucher amounts. The review did not revisit rates, legal scope, stores
or the legacy run.

| Role | Model | Call ID | Coverage |
| --- | --- | --- | --- |
| Finder | `gpt-6-astra` | `9d676d9bb48e4cd596766ac1e3035574` | Source review; asked for the actual Git diff, which was missing from its tool context |
| Continuation | `gpt-6-astra` | `acec8e3467a343f092afaa087a8fc8d6` | Reviewed the exact diff; no candidates |
| Verifier | `claude-fable-5-2` | `146f45c4d8ae42d78098a0fe2684bdab` | Recomputed cents and voucher legs; surfaced the completed-week refusal, inherited voucher description and cross-month rounding note |
| Continuation | `claude-fable-5-2` | `86b993340a254807b91d7413e94543a3` | Checked the complete-week decision and patch at `45b0c63`; no new candidate |

## F1 — Should fix: an employee can complete five workweeks in a month

Location: `crates/domain/src/hourly_pay.rs:498` at the reviewed snapshot.
The initial cap assumed a completed workweek needed seven days within the
month. In the built binary, replacing the example's `lines` with
`[{"weeks":"5","weekly_eur":"500.00"}]` returned `INVALID_HOURLY_PAY`.
A Tue–Thu employee can complete five workweeks in December 2026. A partial
week with worked hours equal to agreed hours correctly refuses, so the first
and last weeks cannot be entered that way instead. Severity: medium-low;
confidence was high for the behavior and conditional on the intended meaning
of a whole week. The parent confirmed a completed workweek counts as whole.

Fixed in `45b0c63`: one shared slot budget for all weekly inputs, allowing
weeks at both boundaries. This does not infer a workweek start. The CLI
regression accepts five whole weeks and checks the ceiling across lines in a
31-day month versus a 28-day month. On the follow-up, the verifier checked
that the cap is the maximum across possible week start days and that the
remaining-slot subtraction cannot underflow. The actual workweek assignment
and boundary-week schedule remain facts from the caller.

Superseded after this review: the cap is now the number of calendar weeks,
Monday to Sunday, that the earnings period touches, so it does assume a Monday
start. This model review does not cover that rule. It was added after the pull
request review, has its own tests, and was then checked on the built binary in
the pull request. A two-day period of Sunday and Monday still accepts two weeks,
because a boundary week may count as whole.

## F2 — Later review: the voucher description still says hourly wage

Location: `crates/domain/src/hourly_pay.rs:1125` and `:1139` at the reviewed
snapshot. The verifier noted that a weekly proposal uses the same
`Tuntipalkka` description as the hourly proposal. Reading the builder and the
synthetic sealed vouchers confirmed it. The label does not affect a voucher's
postings, but changing it can affect whether a repeat preview matches the
sealed request. Severity: low; confidence: high. Preserve the existing
builder as scoped; record the naming choice for later review.

## F3 — Informational: rounding a week split across two months

Location: `crates/domain/src/hourly_pay.rs:599` at the reviewed snapshot.
€450.50 × 7.5/30 and €450.50 × 22.5/30 each land on a half-cent. They round
to €112.63 and €337.88, one cent more than the weekly rate. This is a
consequence of the specified per-line rounding, not an arithmetic defect.
Severity: informational; confidence: high. Both guide languages now tell the
caller to compare the two shares with the agreed weekly wage before paying.

## Independent figure check

The verifier independently obtained gross €1,633.33, withholding €204.17,
employee TyEL €119.23, employee unemployment €12.09, net €1,297.84 and employer
cost €1,968.66. Its accrual and payment postings matched the built-binary
practice run listed in [result.md](result.md). It checked that multiplying
before dividing preserves the exact half-cent case and that the input scales
leave ample Decimal precision to distinguish a non-tie from a tie. Neither
model ran builds or tests. The host ran the focused CLI regressions and the
practice-home validation and seals. No arithmetic defect or hourly-output
regression was found. The result does not verify how an employer assigned the
actual worked weeks to the earnings month.
