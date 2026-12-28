---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: done
priority: normal
epic: editable-vouchers
preparation: ready
lane: voucher-model
lane_seq: 105
collision: [crates/cli]
closed: 2026-12-28
closed_by: agent
---

# Trial voucher commands: readable output and what the first hands-on found

## Description

Found when the trial commands were used by hand after `voucher-change-commands`. The figures were right; these make the output harder to read or a case impossible.

## Acceptance criteria

- [x] Text output says states in words: no `v1`, `retired v2 retired`, `reversal v1`, `voucher none` or changeset kinds such as `voucher_change`. A changed voucher is spoken of by its number. Versions, IDs and hashes stay in `--json`.
- [x] `voucher history` and `voucher changes` show local time to the second and what changed in the content (account, amount, VAT, date), not only that an entry was retired and created.
- [x] `voucher numbers` gives one reason per retirement and, when a number returned through an undo, its present state only.
- [x] `voucher verify` counts live vouchers, and separately the entries in the chain.
- [x] The practice script prints the commands and messages of each case, so that its transcript can be read as documentation.
- [x] Two vouchers from different documents: decide with an example (an invoice and its credit note, two receipts of one purchase) whether merging should be possible in the first version, and write the reason in the plan. Today it is refused.

## Resolution

### 2026-12-28T17:32:13Z · @agent

Readable trial text output, content diffs with local time, present-state number register, separate live/entry verify counts, transcript practice script, and the documented one-document merge decision.
