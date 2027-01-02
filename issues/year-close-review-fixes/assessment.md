# Assessment of the year-close review fixes review

Review: [review.md](review.md).

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | First-day transactions were mistaken for opening balances | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5) |
| F2 | Magnitude check rejected supported signed financial disclosures | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5) |

FIX: 2 · FIX with care: 0 · SPIN-OFF: 0 · DISCUSS: 0 · DROP: 0.

Both confirmed findings affect previous-year figures and were fixed in
`e207a16f` with regression tests before landing. No follow-up issue qualifies:
the two other review observations were already filed from the task
(`entered-comparison-maturity-split` and `sealed-comparison-unrecognised-hash`).
