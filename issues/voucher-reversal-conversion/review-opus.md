# Independent review — voucher-reversal-conversion (R4a)

- **Reviewer:** `claude-opus-5-6` (consult-llm role `verifier`).
- **First independent review:** call `379f762005a64a32ad9c6187f9222a8d`, attempt `8311ec38822146da97f4ae38e1615f65`, snapshot `9187831` (after the focused-review fixes), diff `history/r4a-opus.diff`; static review only.
- **Second independent review after the immutable-number rule change:** call `4297538b5f5f4943aa83a9539e0a7f45`, attempt `de62bde9dc604de2921729d1e094c132`, snapshot `28aa5eb` (base `1899647`), diff `history/r4a-number-change.diff`; static review only.
- **Outcome:** first round found V1-V10, all fixed in `1899647` with tests; second round found V1-V4, all fixed in `e44b4e6` with tests. No must-fix defect remained after those fixes.

## Round 1 — before the immutable-number rule change (V1-V10)

### V1 — Re-importing an overlapping statement after a close broke verification (must-fix)
`journal_verifier_bank.rs` applied the booking/posting date gate whenever a link existed, even when a reimport observation left the link unchanged. The verifier now gates only when `link_changed`, matching the writer. Tested by `overlapping_reimport_after_close_and_authority_edit_in_closing_verify`.

### V2 — Authorised edit in a Closing period failed replay (must-fix)
`bank.transfer` replay checked the posting date without the Closing authority while `voucher.create` already checked it with authority. The duplicate posting-date check was removed; booking-date replay remains. Covered by the same process/bank test.

### V3 — Nested undo was refused for bank-linked vouchers (must-fix)
Undo transfers always stamped the new changeset as link origin, so a second undo saw a stale origin. Undo now restores the link's prior origin from the target's `bank.transfer` op and maps ownership to recreated IDs; replay expects the restored value. Tested in `undo_maps_bank_transfer_links_to_fresh_ids_and_refuses_later_imports`.

### V4 — Editing a hand-booked voucher weakened duplicate-booking detection (must-fix)
Aliases and import origin lived only on the retired entry ID, so an edit hid the bank reference candidate and producer provenance. Alias lookup and import-origin detection now search the whole document across edits. Tested by `editing_a_hand_keyed_voucher_keeps_its_bank_reference_candidate`.

### V5 — Late manual lock refused the cited historical snapshot (should-fix)
Writer and replay required the current live entry within the tenure rather than any slot member created during the tenure. Fixed in `1899647`; the manual/citation/late-lock APIs were later removed by the immutable-number rule.

### V6 — Replay did not tie replacements to what they replace (should-fix)
Verifier now checks create kinds uniformly, document/slot lineage, account/currency conservation for edit/split/merge, undo output fields and evidence, and rebook's unchanged fields. Tested by split/merge/undo/rebook tests and the randomized source-document sequence.

### V7 — Lock and citation replay trusted recorded slot state (should-fix)
Replay derived the expected lock after-state and checked tenure membership and reclaim rules. Fixed in `1899647`; removed with the lock/tenure mechanism by the immutable-number rule.

### V8 — Undoing a merge copied every input's evidence to every restored entry (should-fix)
Undo now copies each prior entry's own evidence plus post-target document supplements, and replay checks the exact evidence set per restored entry. Tested by `undo_merge_restores_each_inputs_own_evidence_and_document_supplements`.

### V9 — No-op edit was accepted (should-fix)
`edit_voucher` now refuses a draft equal to the retired body with `VOUCHER_STATE_CONFLICT`. Tested by `noop_edit_is_refused_and_number_survives_edit_and_undo`.

### V10 — Rebook could add a correction link (should-fix)
The rebook field comparison now includes `corrects`; tested by `rebook_refuses_a_draft_that_adds_a_correction_link`.

## Round 2 — independent review after the immutable-number rule change (V1-V4)

The reviewer read the updated epic plan, item and slice plan and the diff `1899647..28aa5eb` covering schema/projection, writer, number register, close approval, numbering verifier and tests. It found no remaining lock/release/tenure/citation code and confirmed assignment (`MAX(number)+1` under the immediate transaction), slot-number retention through edit/split/merge/undo/reinstatement, close member binding and exact retry replay. It raised four should-fix gaps, all fixed in `e44b4e6`:

### V1 — Number register did not name a rebooked void's replacement (should-fix)
A `rebook.claimed` event produced no output entry ID and empty `replaced_by`, so a voided number's history did not say which voucher carried the amount. The register now names `output_entry_id` as the event's entry and lists it in `replaced_by`. Asserted in `rebook_after_effective_void_and_stale_undo_prevented`.

### V2 — Verifier did not check `replaces` (should-fix)
`replaces` was read and discarded, so a wrong replacement list could still verify. The verifier now parses `replaces` into each create log and requires the exact set: empty for new and rebook, the retired IDs for edit/split/merge/undo, and bank-restore's existing bank-verifier check. Tested by `verifier_rejects_missing_replaces_claim_undo_and_batched_assignments`.

### V3 — Rebook and undo creates were accepted without their marker op (should-fix)
A rebook changeset could omit `rebook.claimed`, leaving the original void undoable and losing the replacement explanation; an undo header or undo create could omit `changeset.undo`. Replay now requires exactly one matching `rebook.claimed` for a rebook create and none otherwise, and requires `undo_target` exactly when the header or create kind is undo. Tested by the same verifier test.

### V4 — Verifier accepted swapped or batched assignments and unchecked document (should-fix)
Replay now requires each `number.assign` to directly follow its own create (`created_idx + 1 == op.idx`) and to name the slot's document, so request order is proven and a batched/swapped assignment list is refused. Tested by the reordered three-way split case in the same verifier test.

## Coverage and residual uncertainty

Round 1 did not re-audit VAT cancellation, gate-off v9 behaviour or the checkpoint protocol in detail; the focused review and the test suite cover those. Round 2 confirmed the changed numbering/close/register logic and did not re-audit unchanged VAT or checkpoint code. Both rounds were static reviews; the caller ran the full local CI gate after fixes.
