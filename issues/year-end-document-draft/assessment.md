# Assessment

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Uncomputed tax as zero tax | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX |
| F2 | Appropriations counted as debt | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F3 | Run draft misses new blockers | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| F4 | Summary links without targets | CONFIRMED | REGULAR | IMPROVES | NONE | HIGH | FIX |

FIX: 4 · DROP: 0 · SPIN-OFF: 0 · DISCUSS: 0.

All four findings affect a draft figure, a sentence about the figures, or a
named missing point, so they were fixed in `b400ee85` with focused tests before
the slice is landed. No finding needed a second reviewer or a follow-up issue.

## Second round

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| S1 | `--output` can write inside the company home | INCORRECT | - | - | - | HIGH | DROP (Rule 1a: not a defect against the issue) |
| S2 | Equity sentences leave out the depreciation difference | CONFIRMED | REGULAR | NEUTRAL | NONE | HIGH | FIX |
| S3 | Stock change read from one row | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX |
| S4 | A carried loss loses its minus sign | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX |
| S5 | A group with one part shows no total | INCORRECT | - | - | - | HIGH | DROP (Rule 1a: not a defect against the issue) |
| S6 | A missing VAT return is called a condition but not counted | CONFIRMED | REGULAR | NEUTRAL | NONE | HIGH | FIX |

FIX: 4 · DROP: 2 · SPIN-OFF: 0 · DISCUSS: 0.

The four confirmed findings each made a sentence false or misleading for some
company, so they were fixed in `45998006` with tests where the wording depends on
a figure. The evidence for each row is in `review.md`. No finding needed a
second reviewer or a follow-up issue.
