# Assessment: year-end review findings

Review: [review.md](review.md). All findings were confirmed locally, fixed in
the commits named below, and covered by tests.

| # | Source | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|---|
| F1 | GPT-6.3 Astra finder | Previously sealed straight-line depreciation could not replay after the remainder fix | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (fixed in `cf6fe06`) |
| F2 | GPT-6.3 Astra finder | Stated closing value disabled legacy penny-depreciation restoration | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX (fixed in `cf6fe06`) |
| F3 | Claude Opus second review | Reversed computed depreciation still appeared in sealed notes | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (fixed in `1b030c9`) |
| F4 | Claude Opus second review | Guide told users to register land, which the close refused | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX (fixed in `1b030c9`) |
| F5 | Claude Opus second review | `CLOSE_YEAR_ADJUSTMENT_CHANGED` docs recommended a failing remedy | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (fixed in `1b030c9`) |
| F6 | Claude Opus second review | Reversal remedy failed for a legacy mistyped opening value | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (fixed in `1b030c9`) |
| F7 | Claude Opus second review | Fully written-off carried asset warned every later year | CONFIRMED | REGULAR | NEUTRAL | MINOR | HIGH | FIX (fixed in `1b030c9`) |

FIX: 7   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

All seven findings were fixed and covered by regression tests before landing;
no follow-up issue is staged.
