# Assessment — voucher-change-commands (R7) independent review

- **Source review:** `issues/voucher-change-commands/review-opus.md`
- **Head assessed:** `95531ee89b7a2f01e229a377c79bad4c4699e0`; findings fixed in `b942234`.
- **Generated:** 2026-12-28T19:30:00Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| V1 | Recording a voided voucher again reports success though nothing is in the books | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| V2 | doctor reports every healthy trial home as broken | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| V3 | A dry run asks for a statement when no statement can help | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX (with care) |
| V4 | Statements and fields an action ignores are accepted and shown | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| V5 | Error catalogue and bank refusal do not match the code | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |

FIX: 4   FIX (with care): 1   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- V1: Confirmed and fixed; seal results carry entry state and live document numbers, and the human lines name retirement and the undo/rebook route.
- V2: Confirmed and fixed; doctor reads the trial marker, accepts journal v13 and refuses marker/store mismatch with named codes.
- V3: Confirmed and fixed; missing statements use `DEPENDENCY_STATEMENT_REQUIRED` with JSON snippets, while impossible changes stay `DEPENDENCY_PROTECTED`.
- V4: Confirmed and fixed; each action validates its allowed fields and refuses conflicting or ignored ones.
- V5: Confirmed and fixed; both language tables and the bank refusal text match the code, including the new `BANK_LINK_CONFLICT` row.
