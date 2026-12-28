# Focused review — voucher-reversal-conversion (R4a)

- **Reviewer:** `gpt-6-astra` (consult-llm role `finder`, call `062e75675af04e20853a90e1656f6887`, attempt `39d685e6cc1d4432b0fd0aa187431157`).
- **Scope:** first focused review required by the task on the initial R4a conversion (model/wire reversal, domain signed effects, ledger writer/schema/replay, verifiers, bank integration, process close preview) against `issues/editable-vouchers/plan.md`, `issues/voucher-reversal-conversion/item.md` and `plan.md`.
- **Snapshot reviewed:** commit `812397b` (implementation diff `history/r4a-focused.diff`); static review only, no builds or tests run.
- **Outcome:** ten findings (F1-F10), all confirmed and fixed in `9187831` with regression tests; the independent second review then checked the fixes and found further gaps. The later immutable-number rule change (commits `6335e97`, `28aa5eb`) removed the numbering-lock and release parts of F3, F6, F7 and F8 and re-reviewed the changed parts in `review-opus.md`.

## Findings and fixes

### F1 — Rebook accepted absorbed merge inputs and bank-dismissed owners (must-fix)
The writer checked only that the retired entry's slot was empty and had no claim, so an absorbed merge part or bank dismissal qualified. `rebook_voucher` now requires the exact still-effective stand-alone void changeset, same document, unchanged fields, approved current siblings and missing amount, and refuses absorbed or bank-dismissed inputs in writer and replay. Tested by `rebook_refuses_absorbed_merge_input_and_bank_dismissed_void` and the rebook verifier checks.

### F2 — Undo could map a bank link to a retired historical ID (must-fix)
Undo rebuilt old IDs for bank-link transfers and rejected every `bank.*` op including permitted transfers. Undo now validates link origins, distinguishes `bank.transfer`, maps links to freshly recreated IDs, restores prior link origins for nested undo, and refuses later imports as stale. Tested by `undo_maps_bank_transfer_links_to_fresh_ids_and_refuses_later_imports` and the randomized bank sequence.

### F3 — Inverted slot-membership check in manual citation (must-fix)
The retired-slot citation branch accepted another slot's snapshot and refused the slot's own. Slot membership was checked in the right direction; later the whole manual/citation lock API was removed by the immutable-number rule.

### F4 — Bank dismissal did not reject split or merged owners (must-fix)
Dismissal now refuses owners whose document was split or merged (and entangled or multi-owner links) in writer and replay. Tested by `dismissal_refuses_split_owner_and_transfer_checks_booking_date_gate`.

### F5 — Replacement bank transfers bypassed the booking-date gate (must-fix)
Link transfers now enforce the bank booking-date gate and the posting/period gate in writer and replay. Tested by the booking-date transfer test and replay checks.

### F6 — Close approval hash included citation-lock status (should-fix)
`ClosePeriodContent::content_hash` now excludes informational snapshot-head fields (and later the removed lock fields entirely). Tested by `journal_close_gate_ignores_unrelated_posting_and_hides_bridge_numbers` and the updated close approval survival test.

### F7 — Number replay did not require reserve/release completeness (must-fix)
The numbering verifier was tightened to enforce complete slot ownership after every changeset. The reserve/release/tenure mechanism was then removed by the immutable-number rule; the replacement verifier enforces assignment completeness, sequential numbers, unique ownership and retirement explanations, with omission and skip tamper tests.

### F8 — Retirement replay allowed changing a locked tenure (must-fix)
Replay derived the expected retirement slot state from the replayed state instead of trusting the recorded after-state. The locked-tenure fields were later removed; the replacement verifier rejects number changes on retirement and validates the complete slot row.

### F9 — Signed-effect APIs read an unverified journal image (must-fix)
`journal_signed_effects` and `journal_live_signed_effects` now verify the journal in the same read transaction before collecting effects. Tested by `signed_effect_reads_refuse_an_unverified_registry_state`.

### F10 — Gated calculations used synthetic creation-rank numbers (should-fix)
`load_mapped_snapshot` now uses the live slot number, not creation rank, as the legacy bridge ordinal for gated calculations. Tested by `gated_calculations_use_live_slot_number_not_creation_rank`.

## Coverage

The finder examined reversal/VAT cancellation shapes, signed-effect net and field presence, number/close rules, reversal pairing and lineage, undo/rebook, bank facts/links, one-writer atomicity, checkpointing, gate-off v9 and verifier replay. It reported no defect in signed-effect negation, account cancellation, savepoint ordering or gate-off compatibility beyond the ten findings above.
