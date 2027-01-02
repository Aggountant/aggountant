---
created: 2026-12-28
updated: 2026-12-29
type: improvement
status: done
priority: high
blocked_by: ['@year-end-document-interview']
closed: 2026-12-29
closed_by: agent
commits:
- hash: 33fbc23d
  summary: 'fix(close-year): separate periods before the move and hold opening balances as opening'
---

# Months before the move to the program disturb the year close

## Description


## Problem

A company that moved its books to the program in the middle of a fiscal year filed the VAT of the earlier months from its previous system. The year close dry run still names those months in `CLOSE_YEAR_VAT_UNFILED`, because the program has no filing for them. The warning does not stop the close, but it hides a month that really is unfiled among months that are in order.

## Expected

The warning distinguishes months before the company's first period with vouchers in the program, or lets a filing made elsewhere be recorded for them.

## The same months in the close and the draft

Trying the year-end draft on a copy of a home whose books moved in at mid-year showed the same cause twice more:

- Each month before the first voucher is a blocker, `subperiod-not-sealed`. It can be closed, although it is empty, but nothing says that this is all it takes; the draft tells the owner that the month's bookkeeping is unfinished, which is not true.
- The draft lists every open month as its own point, so seven or twelve of them bury the points only the owner can answer.

## The interview takes opening balances for events of the year

Seen on a copy of a home that moved in at mid-year and whose opening voucher was recorded, reversed and recorded again with another date:

- The loans question says that 3 100.00 was lent and 1 550.00 repaid during the year. Nothing was: the receivable came in with the opening balances. A true answer is then refused, because it does not match the gross changes.
- The equity question lists the same amount as an increase, a decrease and an increase, and asks the owner for a reason for each.
- The largest single other expense shown as a lead is the opening voucher.
- Before the year has ended, an answer about later events is refused with "confirm today's date" although today's date was given.

## Acceptance criteria

- [x] The VAT warning tells the months before the company's first voucher in the program apart from months that are really unfiled, and says that they belong to the earlier system.
- [x] The close and the draft say of an empty month before the first voucher that it only has to be closed, with the command. Decide whether the close may treat such months as closed without one; record the reason.
- [x] The draft shows open months as one point, for example "Kaudet 1–6/2026 ja 12/2026".
- [x] A synthetic home that moved in at mid-year goes from the first draft to a sealed year in a test.
- [x] A voucher and its reversal cancel out in the interview's movements, and opening balances count as the opening position, not as events, in equity, loans to management and the leads. The figures of the statements do not change.
- [x] What happened before the move, inside the same fiscal year, is asked for where the law needs it (equity and loans to management), with words that say why the program does not know it.
- [x] A question that can be answered only after the year has ended says so.

## Resolution

### 2026-12-29T10:13:29Z · @agent

Done. The VAT warning separates periods before the confirmed opening move as belonging to the earlier system; empty such months only need closing with the command, all open months are one point, opening vouchers are marked or asked once, reversals of openings and pre-move changes are handled, and the after-period question names the ended year. Result, review and assessment are beside the issue.
