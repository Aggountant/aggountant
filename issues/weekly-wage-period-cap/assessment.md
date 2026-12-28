# Assessment: weekly wage period cap

Reviewed snapshot `85989b2`; fixes are in `fb354fe`. [Review and evidence](review.md).

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| F1 | [Whole-week ceiling rejects boundary weeks](review.md#f1--must-fix-whole-week-ceiling-rejects-fully-earned-boundary-weeks) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: use the period slot ceiling for whole weeks too, keeping the one-day whole-week refusal; add the two-boundary-week regression. |
| F2 | [Whole and split weeks defined by worked hours](review.md#f2--should-fix-prose-defines-whole-and-split-weeks-by-worked-hours) | CONFIRMED | REGULAR | IMPROVES | NONE | HIGH | FIX, applied: say hours payable including paid absence in both languages, help and skill, and allocate absence hours by absence date month. |

**Counts:** FIX 2, FIX WITH CARE 0, SPIN-OFF 0, DISCUSS 0, DROP 0. No new issue
was filed. The fix keeps one weekly calculation path and one period cap rule;
there is no new field, stored data or workflow.
