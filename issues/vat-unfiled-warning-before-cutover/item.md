---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: untriaged
priority: normal
---

# Unfiled VAT warning also names months kept in an earlier system

## Description


## Problem

A company that moved its books to the program in the middle of a fiscal year filed the VAT of the earlier months from its previous system. The year close dry run still names those months in `CLOSE_YEAR_VAT_UNFILED`, because the program has no filing for them. The warning does not stop the close, but it hides a month that really is unfiled among months that are in order.

## Expected

The warning distinguishes months before the company's first period with vouchers in the program, or lets a filing made elsewhere be recorded for them.
