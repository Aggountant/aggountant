# Assessment: vat-filing-three-message-fixes

Source: `history/review-vat-filing-three-message-fixes.md`
Head: `764271dba5cb2a62de0871b6c69cb65e3e3ed170`

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Retry guidance drops the restored-home safety warning (`crates/process/src/lib.rs:464`) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (confirmed real impact; fixed in `3452ca8d`, wording in `764271db`) |

FIX: 1   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

No follow-up issues staged. The finding was fixed before landing; the fix
keeps the single retry command and restores the warning not to approve in a
restored copy whose original home may have filed.
