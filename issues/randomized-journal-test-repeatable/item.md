---
created: 2026-12-28
updated: 2026-12-28
type: bug
status: in-progress
priority: high
epic: editable-vouchers
preparation: ready
lane: voucher-model
lane_seq: 108
---

# Randomized journal test is not repeatable and fails now and then

## Description

`voucher_journal::randomized_source_document_sequence_checks_net_numbers_and_lineage` failed once in a full gate with `BANK_ENTRY_POSSIBLY_BOOKED` and passed on the next run. The seed is fixed, but the test picks vouchers in the order of their random IDs, so each run takes another path. The failure is most likely the ledger rightly refusing a bank entry whose amount matches another voucher, which the test's model does not expect. As long as this is not known, a red run says nothing.

## Acceptance criteria

- [ ] A run is repeatable from its seed: choices do not depend on random IDs. A failure prints the seed and the steps.
- [ ] Several hundred seeds run once by hand, and what they find is either a defect, filed on its own, or a refusal the model now expects.
- [ ] The normal test runs a fixed set of seeds and takes no longer than now.
