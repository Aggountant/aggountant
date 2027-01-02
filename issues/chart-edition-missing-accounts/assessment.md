# Assessment of the second chart edition missing accounts review

Review: [review.md](review.md). Both findings were confirmed locally and fixed before landing; the regression tests exercise each path.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | [Maturity notice wording drifted edition A's statement bytes](review.md#f1--maturity-notice-wording-drifted-edition-as-statement-bytes) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (rule 5): keep the old notice verbatim for A and name the new accounts only where they exist. |
| F2 | [Nonzero group memo could show without its zero-valued parent](review.md#f2--nonzero-group-memo-could-show-without-its-zero-valued-parent) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (rule 5): mark the parent visible when adding its memo amount. |

FIX: 2 · FIX with care: 0 · SPIN-OFF: 0 · DISCUSS: 0 · DROP: 0.

- **F1 — fixed.** Edition A's maturity notice text is unchanged; charts carrying the new long-term accounts get the updated wording, pinned by `edition_a_maturity_notice_text_is_frozen`.
- **F2 — fixed.** A nonzero memo contribution marks its parent visible even when offsetting balances make it zero, pinned by `b_memo_parent_stays_visible_when_its_balances_offset`.
