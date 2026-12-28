# Assessment: year-end checks and rerun review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Non-depreciable assets block an otherwise valid year close | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX (fixed in `05fdc9a`) |
| F2 | Closing the adjustment month while approval waits wedged the year close | CONFIRMED | OCCASIONAL | NEUTRAL | MODERATE | HIGH | FIX_WITH_CARE (fixed in `771e6c1`/`05fdc9a`) |
| F3 | Old half-up depreciation prevented replaying a rejected run after upgrading | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX (fixed in `771e6c1`) |
| F4 | Legacy half-up depreciation that now truncates to zero is omitted from reconciliation | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX (fixed in `05fdc9a`) |

FIX: 3   FIX (with care): 1   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

All four findings were fixed with regression tests before landing; no follow-up
issues are staged. The source review is `history/review-year-end-checks-and-rerun.md`.
