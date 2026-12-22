---
created: 2026-12-03
updated: 2026-12-22
type: improvement
status: open
priority: normal
provenance: other
provenance_detail: follow-up decided by the conductor during camt-transfer-between-imported-accounts
source_ref: taskfleet:01m8yn0zqnz509rzzc0t39b7mq/follow-up:dedicated-transfer-account
originating_run: 01m8yn0zqnz509rzzc0t39b7mq
originating_run_kind: spinoff
lane: chart-decisions
lane_seq: 40
collision: [crates/ledger/data/fi-general-2026.json]
preparation: ready
---

# Dedicated transfer (clearing) account for own-account transfers in the bundled chart

## Description

## Problem

Own-account transfers between two bank accounts whose statements are both
imported are booked through a clearing account, so that each statement books
only its own leg (`camt-transfer-between-imported-accounts`). The bundled
chart `fi-general-2026` has no transfer or clearing account, so the
bank-import skill and the user guide steer transfers through
`1730 Muut lyhytaikaiset saamiset`. That works and nets to zero, but 1730 is
also the home of genuine short-term receivables: an unmatched transfer leg
hides among them in the balance sheet, and a reader of the ledger cannot tell
a transfer in transit from a receivable.

Adding an account is not an edit of the bundled file: a new chart edition is
appended to `BUNDLED_CHARTS` and existing homes take it through
`home upgrade`, and there is no `chart` command for a company to add its own
account.

## What a fix needs

A decision on a dedicated account (for example `1990 Siirtotili` / "rahat
matkalla", kind asset) in a new bundled chart edition, then the skill and the
guide pages (`docs/user/{fi,en}/tasks/import-bank-statement.md`, the
`CONTRA_IS_IMPORTED_BANK_ACCOUNT` error-code rows) switched to it. Homes that
already used 1730 keep their vouchers; nothing is rebooked.

Synthetic example: Esimerkki Oy moves 500.00 from 1910 to 1920; today both
legs meet on 1730.

## Decisions

### 2026-12-22T10:37:05Z · @jarimustonen

Yes: add a dedicated transfer account, 1990 Siirtotili, in the next bundled chart edition. Existing vouchers on 1730 stay as they are.
