# Assessment: incomplete run directories

Source: [focused review](review.md). Reviewed snapshot: `d5e5070d`. Fix assessed: `c4a43a41`.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Recovery instruction removes the filing guard before resolving uncertainty | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (applied) |

FIX: 1   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

Following the missing-journal refusal by moving the directory out of
`process/runs` would have removed its possible unresolved filing from the
dispatch guard before the owner established whether a filing was sent. The
error, doctor suggestion, error-code guide (both languages) and troubleshooting
pages now require checking whether a filing was accepted (for VAT, in OmaVero)
and resolving any uncertain outcome, or restoring the journal, before moving
the directory out. The program itself still refuses all non-dotfile state
without a journal. Fixed in `c4a43a41`; tests assert the conditional wording.

The full local gate and the targeted process and CLI tests passed after the
fix. No follow-up issue is needed.
