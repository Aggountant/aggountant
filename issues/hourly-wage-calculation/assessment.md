# Assessment: hourly wage calculation

Reviewed snapshot `a966b0f`. The finder inspected the approval and calculation
paths. The verifier independently calculated the examples and compared them
with code and tests. The worker checked the claims and applied the fixes.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| F1 | [Saved legacy batch bypass](review.md#f1--must-fix-a-saved-legacy-batch-bypasses-the-start-refusal) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX, applied: confirmed-edition guard and bound-batch regression |
| F2 | [Voucher leg test gap](review.md#f2--should-fix-test-the-amounts-on-the-individual-voucher-legs) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: pin every leg and distinguish document/posting dates |
| F3 | [Silent non-bank-day date](review.md#f3--should-fix-flag-a-non-bank-day-payment-date) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: warn and keep the caller's actual payment date |
| F4 | [Holiday-pay exclusion not next to accrual instructions](review.md#f4--should-fix-make-the-accruals-holiday-pay-exclusion-visible) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: one note in each guide |
| F5 | [221 premium mapping questioned](review.md#independent-calculation-and-residuals) | INCORRECT | — | — | — | HIGH | DROP (1a): official reporting guidance separates these increments from base pay |
| F6 | [Deadline roll could falsely extend the time at an eve](review.md#independent-calculation-and-residuals) | INCORRECT | — | — | — | HIGH | DROP (1a): Act 150/1930 §5 includes both eves |
| F7 | [Group life cost omitted if the employer suppresses the case](review.md#independent-calculation-and-residuals) | CONFIRMED | RARE | WORSENS | MINOR | HIGH | DROP (1b): confirmed applicability is an input, and estimating unknown premiums is not a safe fallback |

**Counts:** FIX 4, FIX WITH CARE 0, SPIN-OFF 0, DISCUSS 0, DROP 3. No new issue
was warranted. For the scope decision in F1 the parent chose to stop new
approvals and further legacy effects; no worker default was taken.
