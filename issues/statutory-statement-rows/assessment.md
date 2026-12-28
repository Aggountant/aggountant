# Assessment: statutory statement rows

Review: [review.md](review.md). The decision table concerns the initial implementation; fixes and follow-up are noted below.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | [Generic impairment understated operating profit](review.md#f1--generic-impairment-understated-operating-profit-p1-high) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (rule 5): name and refuse the ambiguous account. |
| F2 | [Maturity omitted without enough information](review.md#f2--maturity-omitted-without-enough-information-p1-medium-high) | CONFIRMED | OCCASIONAL | IMPROVES | MAJOR | HIGH | SPIN-OFF (rule 3): bind a maturity split to the close input and approval. Mitigated here by a named disclosure. |

FIX: 1 · FIX with care: 0 · SPIN-OFF: 1 · DISCUSS: 0 · DROP: 0.

- **F1 — fixed.** A synthetic credit to financial securities paired with a debit to `6100` now refuses by account. No alternative expense category is inferred from the aggregate.
- **F2 — mitigation in this slice.** The new maturity notice lists balances presented as current, using the same account placement as the figures, including reversed VAT and overdrafts. Known long-term debt stays separate. The notice is bound in the approved statements and appears in the dry run for the projected position. The parent chose the notice rather than a new input in this slice; the structural fix remains in `@year-end-maturity-input`.

## F2 follow-up: record the actual split

- **When:** A company has an outstanding receivable or payable and part or all of it is contractually due more than one year after fiscal year-end.
- **What the user sees:** The notice lists accounts presented as current. It cannot say which due dates are later without being told. With an explicit split, the preparer can confirm which amount belongs in the long-term disclosure.
- **Why it matters:** The economic category and the maturity answer different questions. Filing a trade receivable under investments would change its nature, and showing no long-term portion can overstate liquidity.
- **Why it needs its own design:** The split is a new close input and must be checked against post-adjustment balances, encoded in the approved figures, and invalidate stale plans without changing earlier seals.
- **Until then:** Reclassify only when the chart has a suitable long-term account of the same nature; otherwise arrange the separate presentation with the preparer. Do not book a receivable into an unrelated category to clear a notice.
