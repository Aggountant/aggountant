# Assessment: hourly wage calculation

Reviewed snapshot `10cf88e`. The finder inspected the approval and calculation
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

## Maintainer review of PR #41

Read against the PR tip `0285568` before applying the follow-up.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Payment proposed without a sealable or matching accrual | CONFIRMED: preview only read the chart and calendar | REGULAR | IMPROVES | MINOR | HIGH | FIX: shared fiscal gate, exact-key check, explicit dependency and booking blocker |
| 2 | Account kinds alone are insufficient, and some selections were not checked | CONFIRMED: checks ran only in draft construction and omitted same-year accrual | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX: validate all roles against the active chart and show names and IDs; allow legitimate liability sharing |
| 3 | Twenty-five new payroll errors were missing from `explain`; eight were untested | CONFIRMED: the two bundled guide tables did not name them, and the refusal cases were absent | OCCASIONAL | IMPROVES | NONE | HIGH | FIX: update both bundled tables and cover all 25 error paths |
| 4 | No bundled skill guided hourly wage work | CONFIRMED: existing register skill covers filings, not wage calculations | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX: one opt-in task skill without repeating the command schema |
| 5 | Pending legacy rejection required a broker; an approved run had no safe terminal exit | CONFIRMED: broker construction ran first, and an answered gate cannot be answered again | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX: local rejection of the pending gate; explain reconciliation for approved runs without rewriting outcome or driving effects |
| 6a | Test-only rate substitution exercised paths not available in the binary | CONFIRMED: `#[cfg(test)]` redirected `resolve_rates` | OCCASIONAL | IMPROVES | NONE | HIGH | FIX: use the shipped resolver against saved legacy state; keep coverage of refusals, calculation and voucher proposals |
| 6b | No-card rate lacked validity; retained income types lost their provenance note | CONFIRMED: rate had no date range and only the JSON catalog was retained | OCCASIONAL | IMPROVES | NONE | HIGH | FIX: bound the no-card rate to supported dates, restore the catalog note, and document the next-edition rule |
| 6c | `status.md` says the fifth, whereas payroll computes the adjusted due date | CONFIRMED for `payroll compute`; the old wording is still true for the separate filing workflow's display | OCCASIONAL | IMPROVES | NONE | HIGH | FIX: distinguish the displays and pin a Saturday rollover |
| 6d | A non-bank-day payment date succeeds with a warning; age bounds use supplied ages | CONFIRMED as observations, not defects: date is an actual payment fact, not a due-date calculation, and the supported age range is explicitly checked | RARE | WORSENS | MINOR | HIGH | DROP (1b): do not silently substitute dates or collect a birth date when scoped age facts suffice |

No new issue was needed. This follow-up did not recheck or change statutory amounts.
The preview reuses the seal's key and posting checks rather than creating a
second period model. Its only workflow addition is dependency metadata; it
does not change what generic `voucher seal` accepts.

## Assessment of the follow-up review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| F1 | [Moved payday would book expense twice](review.md#pr41-f1--must-fix-a-moved-payday-can-duplicate-an-already-booked-expense) | CONFIRMED: built CLI returned a direct expense debit after the accrual was sealed | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX, applied: look up the accrual key even when the new payment is same-year |
| F2 | [Replay hides accrual skipped out of sequence](review.md#pr41-f2--should-fix-an-out-of-order-seal-hides-the-still-missing-accrual-on-recompute) | CONFIRMED: the preview had already checked that the accrual was not sealed, but discarded that fact | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX, applied: name the missing accrual on payment replay; leave the generic seal interface unchanged |
| F3 | [Corrections do not change the matching sealed request](review.md#pr41-f3--limitation-separately-correcting-an-accrual-does-not-change-its-sealed-request) | CONFIRMED: exact replay identifies one immutable voucher, not the current balance of all related postings | RARE | WORSENS | MODERATE | HIGH | DROP (1b) as a code change: no reliable correction link or amount inference; tell the bookkeeper to check the corrections |
| F4 | [Read-only fiscal preview need not have the write schema](review.md#pr41-f4--refuted-as-a-regression-the-preview-does-not-require-the-writers-schema-version) | INCORRECT as a regression: the previous calendar reader also bypassed migrations and the new lookups require no table added after v7 | — | — | — | HIGH | DROP (1a): verified with a disposable v7 fixture and active writer |

**Counts:** FIX 2, FIX WITH CARE 0, SPIN-OFF 0, DISCUSS 0, DROP 2.
The two fixes were covered by binary regressions. No issue was filed.
