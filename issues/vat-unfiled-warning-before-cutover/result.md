# Result

A company that moves its books into the program mid-year no longer looks like it recorded its opening balances as business events or left earlier months' VAT unfiled.

- Opening vouchers carry an optional `opening_balance: true` mark in the draft and sealed body; absence of the mark writes the same canonical bytes as before. Where an older home does not mark them, the year-end draft asks once for the opening voucher numbers and records that answer in the private year file. A voucher description mentioning opening balances is never evidence.
- Exact reversals cancel only where at least one side is an opening candidate; an ordinary loan paid out and repaid stays two gross movements. Confirmed opening vouchers are the opening position in equity and management-loan reconciliation, are left out of the largest-expense lead, and their net pre-move difference is asked with wording that says the program does not know what happened before the move. Equity answers can give gross pre-move increases and decreases when both happened.
- The VAT warning separates periods before the first confirmed opening move as belonging to the earlier system from returns that are really unfiled. Only periods whose last day precedes the move are earlier-system. Empty months before the first voucher are named as needing only closing, with the `aggountant run start close-period --period <kausi>` command.
- All open periods are one draft point, for example `Kaudet 1–5/2025 ja 7–12/2025`. The after-period question says it can be answered only after the year has ended, and an early answer is refused with that reason instead of a wrong-date message.
- Statements and sealed-year bytes are unchanged for homes without these cases.

## Verified

- Process tests: `midyear_move_draft_to_sealed_year_and_interview_uses_opening` builds a home that moved at 30 June 2025 (period 2025 for the built CLI check; the test fixture mirrors it), records the opening, reverses it and records it again with `opening_balance: true`, takes the draft through the grouped open-period point, the earlier-system/unfiled VAT warning, wrong and corrected equity/management answers, and seals the year with result 3,800.00 and assets/equity 13,300.00. `opening_question_is_asked_once_and_description_words_are_not_evidence` checks the ask-once answer and that a description saying “Avaavat saldot” does not mark a voucher. `equal_loan_advance_and_repayment_are_not_cancelled_as_a_reversal` checks ordinary opposite loan movements stay gross.
- Domain tests cover the interview catalogue and equity rendering; model tests cover the optional opening mark round-trip; `scripts/ci-local.sh` passed on stable and MSRV including fmt, clippy, cargo-deny, workspace tests and the user-guide check.
- A focused GPT-6.3 Astra review (call `04354fd752364058a6ed1fa3f5b752b1`) found six issues; all were confirmed and fixed in `4594cc1d` and the clippy follow-up. Report and assessment are `review.md`, `assessment.md` and `assessment.json` beside this issue.

## What I saw with the built program

Using the built binary on a synthetic home for 2025 (the machine clock was 29.12.2026, so the 2025 year was the one that could be closed; otherwise same amounts and dates as 2026):

1. First draft, with June already closed to select monthly periods and the rest open: one point `Kaudet 1–5/2025 ja 7–12/2025`; its detail says the empty Jan–May periods only need closing with `aggountant run start close-period --period <kausi>`, while Jul–Dec bookkeeping is still unfinished. The VAT warning separates `1–6/2025` as belonging to the earlier system from the unfiled `7–12/2025` returns. Equity asks what happened before the move (the 500.00 dividend reduced retained earnings), management asks to include pre-move changes, and the special-cases lead is the 300.00 rent, not the 900.00 opening expense.
2. Wrong answer: explaining the pre-move equity change as `investment` was refused with `DOCUMENT_ANSWER` (“Selitys ei sopi kirjaukseen…”). The corrected `dividend` answer produced the equity table with opening 7,500.00, decrease 500.00, closing 7,000.00 and result 3,800.00.
3. Correction: the management loan was recorded with terms “Korko 4 %.”, then corrected with reason “Tarkennettu lainaehto.” to “Korko 4 %, laina erääntyy 2027.”; revision advanced and the prior answer remained in the private file.
4. After closing the remaining months, `close-year start` succeeded, the four approvals completed, and `archive/2025/tilinpaatos.json` held result `3800.00`, assets `13300.00`, equity+liabilities `13300.00`.

## After trying it on a home with unmarked openings

The first version asked about openings only once the previous year's figures were given, so the first draft still told an opening, its reversal and its repetition as loans and equity changes of the year. The question also asked an owner for voucher numbers without naming any. Now:

- The question comes in the first draft and lists the vouchers that change equity, with date and description. Without such a voucher it is not asked.
- Until it is answered, and until the previous year's figures are given when an opening came in during the year, no question tells gross movements. An answer about loans to management that comes too early says what to give first.
- `unmarked_openings_are_asked_about_in_the_first_draft` covers it.

## Decisions for later review

- **Empty pre-first-voucher months are not auto-closed.** Chosen: require the ordinary close for them, with the command in the blocker and draft. Alternative: let close-year treat them as sealed because they are empty. A period's state is the ledger's authoritative state and the basis of VAT reporting and reopen rules; an implicit seal would make the state claim a close that never happened. The reason is recorded here and in the close-year skill.
- **Opening vouchers need an explicit mark, with a once-only interview fallback.** Chosen: `opening_balance: true` on drafts/bodies, and a question with voucher numbers where an older home lacks it. Alternative: infer from descriptions or dates. Descriptions are untrusted prose; an ordinary first-year voucher can look like an opening. The marked serialization omits false, so old sealed bytes are unchanged.
- **Only exact reversing pairs of opening candidates cancel.** Chosen: pair opposite postings only when at least one is an opening candidate. Alternative: cancel every opposite pair. Ordinary loans paid out and repaid have opposite postings and are real events.
- **Earlier-system periods come only from a confirmed opening move.** Chosen: boundary from surviving confirmed opening vouchers (date on old last day closes old month; date on first day opens new month); without one, ordinary unfiled warnings stay. Alternative: first voucher date always. A quiet January start in a continuing business is not a move.
- **Equity pre-move gross changes are optional in the answer.** Chosen: `before_move` entries with increases, decreases and reason, whose difference must equal the listed movement. Alternative: a new question. This keeps the existing answer key and lets the owner give both directions when the books only show net.
