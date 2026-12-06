---
created: 2026-11-23
updated: 2026-12-06
type: bug
status: fixed
priority: normal
provenance: ai-review
source_ref: taskfleet:01m84vp4m5465em0twa01qgnc0/review-finding:transfer-two-imported-accounts
review_source: ai-review
originating_run: 01m84vp4m5465em0twa01qgnc0
originating_run_kind: spinoff
review_target: diff 06be3de..HEAD (camt-import-manual-bank-vouchers)
assessment_classification: CONFIRMED
assessment_outcome: SPIN_OFF
labels:
- ai-review-model:claude-fable-5-2
lane: bank-import
lane_seq: 50
collision: [crates/import, crates/ledger/src/bank_event.rs, skills/capture-receipt]
closed: 2026-12-03
closed_by: worker
commits:
- hash: 3d5a861
  summary: refuse a transfer contra on another imported bank account
- hash: 8a2e81a
  summary: believe a liability bank leg, one bank_account per statement
- hash: 5397b95c88f77291f03595fb8f4a07160d245a42
  summary: 'issues: close camt-transfer-between-imported-accounts'
- hash: c8bec29f1cd65008606c0ed955a0fadbab2da7ee
  summary: 'bank import: believe a liability bank leg, one bank_account per statement'
- hash: 5f86695f53de259347ee53736f9ab336c25ada19
  summary: 'bank import: refuse a transfer contra on another imported bank account'
- hash: ae769716eed41b6381d62e8a2354813e5a36ae74
  summary: 'issues: file follow-ups of camt-transfer-between-imported-accounts'
---

# camt import books an own-account transfer twice when both accounts' statements are imported

## Description

## Problem

`import camt053 seal` can book an own-account transfer twice when the company
imports the statements of both bank accounts and the agent books the transfer
directly between the two bank ledger accounts.

Synthetic reproduction (Esimerkki Oy, accounts 1910 current and 1920 savings,
fictional IBANs):

1. Import the 1910 statement. Its entry `REF-OUT` (500.00 EUR out) is
   assigned `contra_postings: [{account: 1920, amount: 500.00}]`, so the
   import seals Dr 1920 500 / Cr 1910 500 under event key
   `bank-import:holvi:<iban-1910>:REF-OUT`.
2. Import the 1920 statement. Its entry `REF-IN` (500.00 EUR in) has a
   different event key, so it is new; an assignment that books it against
   1910 seals a second voucher. The same 500.00 moved once and is booked
   twice; no conflict is raised.

The candidate search added for `camt-import-manual-bank-vouchers`
(`possible_bookings` in `crates/ledger/src/bank_event.rs`) deliberately
skips every voucher under the import's own key prefix, because such a
voucher books the transaction its key names. For a transfer that is only
half true: it also books the other account's leg. Including import vouchers
of another account in the search would stop the batch, but there would be
no truthful way out, because `bank_event.voucher_number` is unique (fiscal
schema v9) and a voucher can be bound to one bank transaction only. The same
limit leaves a hand voucher that books several payments (for example a
month's card payments in one voucher) with only one bindable payment; the
others must be reversed by correction vouchers before the import books them.

## What a fix needs

A decision on recording several bank events per voucher (which posting each
event stands for), which is a schema change beyond an additive table, and
then candidate search over import vouchers of other accounts. Until then the
skill could steer the agent to book transfers through a clearing account so
each statement books only its own leg.

Found by the verifier while reviewing `camt-import-manual-bank-vouchers`;
pre-existing, not introduced by that change.

## Decisions

### 2026-12-03T19:02:23Z · @conductor

Product owner 2026-12-03: accepted. Do the narrow fix (skill steers own-account transfers through a clearing account; the import stops or warns when a contra posting hits another imported bank account), and in the same work design the schema change that lets one voucher stand for several bank events (which posting each event stands for). The schema change is a decision to bring to the product owner before it is built: it is a one-way fiscal migration.

## Resolution

### 2026-12-03T19:44:00Z · @worker

Narrow fix built (CONTRA_IS_IMPORTED_BANK_ACCOUNT, cross-account import candidates, one bank_account per statement, clearing route via 1730 in skill and guide); schema change designed in schema-plan.md, decision tracked as bank-event-several-per-voucher. See result.md.
