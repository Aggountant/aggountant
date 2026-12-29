---
created: 2026-12-28
updated: 2026-12-29
type: improvement
status: untriaged
priority: high
blocked_by: ['@year-end-document-interview']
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

## Acceptance criteria

- [ ] The VAT warning tells the months before the company's first voucher in the program apart from months that are really unfiled, and says that they belong to the earlier system.
- [ ] The close and the draft say of an empty month before the first voucher that it only has to be closed, with the command. Decide whether the close may treat such months as closed without one; record the reason.
- [ ] The draft shows open months as one point, for example "Kaudet 1–6/2026 ja 12/2026".
- [ ] A synthetic home that moved in at mid-year goes from the first draft to a sealed year in a test.
