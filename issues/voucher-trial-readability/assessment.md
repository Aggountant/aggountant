# Assessment — trial voucher readability

- **Source review:** `issues/voucher-trial-readability/review.md`
- **Head assessed:** working tree on `8c929ac1`; findings fixed in `433eb9d3`.
- **Generated:** 2026-12-28T19:40:00Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Slot-filtered history misreports splits and merges | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F2 | Successful text output still exposes voucher IDs | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F3 | Split/merge content output hides document-date changes | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |

FIX: 3   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: Confirmed; attach the full changeset transitions for each changeset touching the selected slot and render full split/merge content in history; regression added.
- F2: Confirmed; use resolved numbers for history hints and reversal headings, never raw selectors.
- F3: Confirmed; print and label document and posting dates in multi-entry content blocks when they differ; regression added.
