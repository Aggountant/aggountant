# Assessment — voucher-reversal-conversion (R4a) independent reviews

- **Source review:** `issues/voucher-reversal-conversion/review-opus.md`
- **Heads assessed:** round 1 at `9187831` (fixed in `1899647`); round 2 at `28aa5eb` after the immutable-number rule change (fixed in `e44b4e6`).
- **Generated:** 2026-12-28T16:15:00Z

| # | Round | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|---|
| F1 | 1 | Re-importing an overlapping statement broke verification | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F2 | 1 | Authorised Closing edit failed bank transfer replay | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| F3 | 1 | Nested undo refused for bank-linked vouchers | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F4 | 1 | Editing weakened duplicate-booking detection | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| F5 | 1 | Late manual lock refused cited historical snapshot | CONFIRMED | RARE | IMPROVES | MINOR | HIGH | FIX |
| F6 | 1 | Replay did not tie replacements to what they replace | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX |
| F7 | 1 | Lock/citation replay trusted recorded state | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| F8 | 1 | Undo merge copied every input's evidence | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F9 | 1 | No-op edit was accepted | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F10 | 1 | Rebook could add a correction link | CONFIRMED | RARE | IMPROVES | MINOR | HIGH | FIX |
| F11 | 2 | Number register did not name rebooked replacement | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F12 | 2 | Verifier did not check replaces | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX |
| F13 | 2 | Rebook/undo creates accepted without marker op | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| F14 | 2 | Verifier accepted batched/swapped assignments | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |

FIX: 14   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1-F4: Confirmed in bank replay/transfer/alias paths; fixed and regression-tested in `1899647`.
- F5, F7: Confirmed in lock replay/writer; fixed in `1899647`, then the lock/tenure mechanism was removed by the immutable-number rule (`28aa5eb`).
- F6: Confirmed in replay create-kind/replaces/lineage checks; fixed and strengthened by F12 comparison.
- F8-F10: Confirmed in undo/evidence, no-op edit and rebook fields; fixed and tested.
- F11-F14: Confirmed in the post-rule-change review; register names rebook output, verifier checks replaces sets, requires rebook/undo markers and assignment creation order/document; fixed in `e44b4e6` with tests.
