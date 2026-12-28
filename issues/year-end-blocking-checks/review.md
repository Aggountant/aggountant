# Review: year-end blocking checks and rerun after reject

- **Finder:** GPT-6.3 Astra (`gpt-6-astra`), role `finder`, native call `136248d6b67c40259c404d700f50333e`.
- **Follow-up:** GPT-6.3 Astra (`gpt-6-astra`), same thread, role `continuation`, native call `0b09ded0fc774b4ba4a56aa4f7270637`, supplied the requested diff `ece4ef3..771e6c1`.
- **Verifier:** none; routine review, and local evidence plus repeatable tests settled every candidate.
- **Randomness / rigour:** routine.
- **Snapshot:** finder inspected the repository and the change from `ece4ef3` to the pre-fix commit (`77cb9eb`, code-equivalent to `871ec66` after rebase onto `feature/year-end`); the continuation checked `ece4ef3..771e6c1`; final fixes are in `05fdc9a` and `0b7444b`. The finder returned a `## Context request` for the diff; it was supplied in the continuation call.

## Confirmed findings

### F1 — Non-depreciable assets block an otherwise valid year close

- **Severity:** must-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`is_fixed_asset_account`, fixed-asset reconciliation).
- **Claim / broken invariant:** The reconciliation included every asset account prefixed `10`, `11` or `13`, including land (`1100`) and advances/construction in progress (`1060`, `1190`), which the depreciation register cannot represent (the bundled policy has no non-depreciating class).
- **Evidence:** The bundled chart has `1060 Ennakkomaksut aineettomista hyödykkeistä`, `1100 Maa- ja vesialueet` and `1190 Ennakkomaksut ja keskeneräiset hankinnat`; the previous check treated their balances as register discrepancies. Local check and regression test `non_depreciable_fixed_assets_do_not_block_the_year_close` confirm the refusal before the fix and the accepted close after it.
- **Impact:** A company holding land or advances could not close its year with correct figures.
- **Fix (applied in `05fdc9a`):** Exclude those three non-depreciable accounts from the register reconciliation; keep the check for depreciable fixed-asset accounts and add the regression test. The guide now says the register covers depreciable fixed-asset accounts.

### F2 — Closing the adjustment month while approval waits wedged the year close

- **Severity:** must-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`answer_close_year`, `run_seal_adjustments`, `seal_close_year_correction`, `current_adjustment_period`).
- **Claim / broken invariant:** An adjustment period that was closed between starting the run and approving/sealing left the saved posting date stale. The approval was recorded before sealing, sealing failed `PERIOD_SEALED`, resume repeated it, the gate could not be rejected, and the new one-open-run rule refused a replacement.
- **Evidence:** The old flow consumed `GateAnswered` then posted to the saved date. Local reproduction test `a_period_closed_while_the_adjustments_gate_waits_moves_unsealed_adjustments_to_the_next_open_period` now passes: after closing `2027-Q1` while `ApproveAdjustments` waits, the unsealed depreciation is posted to `2027-Q2` and the year completes.
- **Impact:** An ordinary sequential workflow could permanently wedge a fiscal year close with no answerable gate and no replacement run.
- **Fix (applied in `771e6c1`, refined with `05fdc9a`):** Resolve the currently open adjustment period for unsealed adjustments/corrections at approval and sealing time; keep each already sealed voucher's original posting date; update the persisted posting period when it changes; check an open period exists before recording the gate answer and leave the gate answerable on refusal.

### F3 — Old half-up depreciation prevented replaying a rejected run after upgrading

- **Severity:** must-fix; confidence high.
- **Location:** `crates/domain/src/closeyear.rs`, `crates/process/src/close_year.rs` (`reconcile_existing_depreciation`).
- **Claim / broken invariant:** An already sealed adjustment from a run rejected before the rounding change (for example `703.13` where truncation now gives `703.12`) was compared with a freshly computed draft, refused as changed, and could not be completed or replaced.
- **Evidence:** Local regression tests `an_already_sealed_old_rounding_depreciation_is_replayed_unchanged` (positive amount) and `an_old_rounding_depreciation_that_now_truncates_to_zero_is_replayed` (the follow-up continuation finding: `0.02 x 25 % = 0.005`, old `0.01`, new line omitted) now pass.
- **Impact:** A rejected pre-upgrade year close could become impossible to finish after upgrading, leaving the year open with no valid path.
- **Fix (applied in `771e6c1` and the zero-line part in `05fdc9a`):** Recognise a sealed voucher that matches the current draft except for the one-cent half-up difference (including a line truncated to zero), reuse its original amount and posting date, and plan the register from that amount. Genuinely changed input still differs from both candidates and is refused with `CLOSE_YEAR_ADJUSTMENT_CHANGED`.

## Dropped candidates

None. The finder returned three candidates; the continuation returned one further edge of F3. All four were checked against the code and fixed with regression tests.

## Coverage and residual risk

The finder and continuation read the issue texts, the changed process/domain code and tests, the CLI help and the guide pages. The caller ran the full workspace test suite, clippy, the user-guide check, the error-catalogue tests and the new regression tests. No independent verifier was called: this is a routine code review and local reproducible tests settled every claim. Residual risk: the fixed-asset account scope is expressed for the bundled chart's non-depreciable accounts; a future chart edition adding another non-depreciable fixed-asset account must extend that list with the account data.
