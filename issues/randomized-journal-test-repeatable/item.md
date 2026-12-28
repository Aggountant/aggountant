---
created: 2026-12-28
updated: 2026-12-28
type: bug
status: fixed
priority: high
epic: editable-vouchers
preparation: ready
lane: voucher-model
lane_seq: 108
closed: 2026-12-28
closed_by: agent
---

# Randomized journal test is not repeatable and fails now and then

## Description

`voucher_journal::randomized_source_document_sequence_checks_net_numbers_and_lineage` failed once in a full gate with `BANK_ENTRY_POSSIBLY_BOOKED` and passed on the next run. The seed is fixed, but the test picks vouchers in the order of their random IDs, so each run takes another path. The failure is most likely the ledger rightly refusing a bank entry whose amount matches another voucher, which the test's model does not expect. As long as this is not known, a red run says nothing.

## Acceptance criteria

- [x] A run is repeatable from its seed: choices do not depend on random IDs. A failure prints the seed and the steps.
- [x] Several hundred seeds run once by hand, and what they find is either a defect, filed on its own, or a refusal the model now expects.
- [x] The normal test runs a fixed set of seeds and takes no longer than now.

## Resolution

### 2026-12-28T18:15:02Z · @agent

Randomized journal test is seed-repeatable, prints seed and steps on failure, models the ledger's bank same-amount refusals, and passes the normal fixed-seed test and a 300-seed manual sweep. No ledger defect found; no production code changed.
