# Assessment: year-end rerun after reject review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F2 | Closing the adjustment month while approval waits wedged the year close | CONFIRMED | OCCASIONAL | NEUTRAL | MODERATE | HIGH | FIX_WITH_CARE (fixed in `938557c`/`63be7a4`) |
| F3 | Old half-up depreciation prevented replaying a rejected run after upgrading | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX (fixed in `938557c`) |
| F4 | Legacy half-up depreciation that now truncates to zero is omitted from reconciliation | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX (fixed in `63be7a4`) |

FIX: 2   FIX (with care): 1   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

All three findings were fixed with regression tests before landing; no follow-up
issue is staged. The combined source review of the two year-end slices is split
between this file and `issues/year-end-blocking-checks/assessment.md` so each
issue records its own findings.
