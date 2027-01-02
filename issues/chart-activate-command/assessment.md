# Assessment of the first chart-activate-command review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Activation could change an opening-only source year | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5) |
| F2 | Dry-run and stale refusal could create optional stores | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX_WITH_CARE (Rule 4) |
| F3 | Edition eligibility contradicted exact-retry behaviour | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5) |

FIX: 2   FIX (with care): 1   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

All confirmed findings were fixed before the independent second review; the continuation's two refinements were fixed in `70258823`. No issues were staged.
