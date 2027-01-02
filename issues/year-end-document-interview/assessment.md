# Assessment: year-end interview

Source: [Focused review](review.md), snapshot `bd65a920`.

| ID | Confirmation | Likelihood | Readability | Architecture | Confidence | Decision | Evidence |
|---|---|---|---|---|---|---|---|
| F1 | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX_WITH_CARE | Same-balance, opposite 5,000-euro corrections reopen commitments. Reconfirming no loans without reconciling gross activity fails. |
| F2 | CONFIRMED | REGULAR | IMPROVES | NONE | HIGH | FIX | Advancing the clock a day reopens the question; an old coverage date cannot close it. |
| F3 | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX | The preview includes the 1,000-euro addition as well as the independently expected −20,427.39 total. |

All three were fixed and checked in `document_interview_both_examples_and_private_correction`. A single labelled addition list replaced two inconsistent representations of the capital-loss bridge. The evidence binding now distinguishes gross loan movements that are invisible in a closing balance. No new approval, export or maturity-supplement path was added.

## Second round

Source: [Focused review](review.md#second-round), snapshot `cec4f3e6`.

| ID | Confirmation | Likelihood | Readability | Architecture | Confidence | Decision | Evidence |
|---|---|---|---|---|---|---|---|
| F1 | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX | A July–June company with an entered 2025–26 comparison: with the lookup restored the new test fails with `FiscalYearUndefined`, and with the fix it passes. |
| F2 | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX | 10,000.00 paid in and returned in the same year now gives 0.00, 10,000.00, −10,000.00 and 0.00 in the test. |
| F3 | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX | The test records a dividend and then an event, and the proposal is asked again. The daily confirmation that nothing happened does not reopen it. |
| F4 | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX | Checked against the decree's text (3:10, fourth and fifth subsections). "None of these" could have been false for a company with a subsidiary. |
| F5 | CONFIRMED | RARE | NEUTRAL | NONE | HIGH | FIX | Confirmed as a missing prompt, not as a wrong figure or note. The question about events after the year end now names equity falling below zero, and the event is disclosed there. A separate flag and calculation were left out: the books hold no figures for that date, and the notice is the board's own act. |
| F6 | CONFIRMED | RARE | NEUTRAL | NONE | HIGH | FIX | Checked against the decree's text (3:12, items 2 and 4). The question now asks for it and says what to do when the shares have none. |

All six were fixed before landing. F5 was fixed with the smaller change described above.
