# Assessment: year-end-hand-kept-assets

Review: [review.md](review.md).

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| H1 | A carried asset without a class gave no warning when nothing was booked | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX (fixed in `c31cfa8`, zero-value refinement in `1b030c9`) |
| H2 | An asset not depreciated at all still had to name depreciation accounts | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX (fixed in `c31cfa8`) |
| H3 | An already sealed rounded-up depreciation needed a tested way through | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX (fixed in `cf6fe06` and `1b030c9`) |

FIX: 3   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

All three were fixed with regression tests; the proposal's approach was kept.
No follow-up issue is staged.
