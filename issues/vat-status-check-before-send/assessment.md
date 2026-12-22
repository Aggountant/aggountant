# Assessment: VAT status before first dispatch

## Maintainer review of PR #37

| # | Finding | Confirmation | Likelihood | Readability | Architecture | Confidence | Decision and evidence |
|---|---|---|---|---|---|---|---|
| 1 | The wording understates the visibility delay | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX. The changelog and guide implied a much shorter blind window than the guide's OmaVero processing estimate. No API visibility bound has been measured. Both languages say not to approve in a restored copy while the outcome of an original filing is uncertain. |
| 2 | Replacement period status could change without stopping dispatch | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX. The pre-dispatch period response was discarded once it passed the non-expired check. A scripted `Processed` → `Being Processed` period change now refuses even with the same processed return still visible. The live response combination remains unverified. |
| 3 | Later readers cannot recover from a failed read | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX. An answered filing gate with a `Planned` submit was shown as `running`. Derive `needs_attention` and a single answer template from those same journal facts for show, list and resume; no store change. |
| 4 | CLI resume does not dispatch | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX. `ProcessEngine::resume` calls `resume_file_vat_before_filing`, not `resume_file_vat`. The product guidance is explicit re-approval, never resubmission of an uncertain attempt. |
| 5 | Pre-dispatch regressions were missing | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX. Table-driven refusal checks verify no attempt and a still-planned submission. A mock records both reads before submission; a failed second read is tested with a healthy response queued to detect automatic retries. |
| 6 | The restore warning was left as a handoff | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX. The branch had proposed text only in the result. The revised wording is on both restore pages. |

## Follow-up diff assessment

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | A fresh replacement preview could be mistaken for resolving an earlier filing | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX — state the safety condition in the refusal and the guide. `read_fileable_vero_period` accepts non-expired replacement statuses; a processed return in force is necessary but does not disprove another pending return. The live combination is unverified, so no new status allow-list. |
| F2 | A no-longer-processed return produced a same-approval retry instruction | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX — route the refusal to the same reject-and-re-preview guidance, not the failed-read path. The scripted pending-return case asserts the updated instruction and that no attempt was made. |

FIX: 2 · FIX (with care): 0 · SPIN-OFF: 0 · DISCUSS: 0 · DROP: 0 (confirmed actionable findings). The non-findings and coverage limits are in `review.md`. No new issues were filed.

## Initial branch review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Document how to continue after approval but before dispatch[^f1] | CONFIRMED | RARE | IMPROVES | NONE | HIGH | FIX — documented in both guides |
| F2 | Pending external replacement may still be invisible[^f2] | UNABLE_TO_VERIFY | — | — | — | LOW | DROP (Rule 1a: no authority evidence of the response combination) |

FIX: 1 · FIX (with care): 0 · SPIN-OFF: 0 · DISCUSS: 0 · DROP: 1

The initial review led to documenting the recovery command for a still-Planned proposal. The maintainer's later review identified the narrower pre-dispatch status comparison above without changing the shared preview fileability rule.

[^f1]: `review.md`, F1. The CLI's generic resume does not dispatch a Planned VAT submission. The explicit `approve-filing` retry does, and exercises the same journal state that a read failure leaves.
[^f2]: `review.md`, F2. The public overview lists the operations but does not document this interaction; the developer portal requires sign-in. No endpoint was called.
