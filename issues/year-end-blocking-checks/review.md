# Review: year-end blocking checks

- **Finder:** GPT-6.3 Astra (`gpt-6-astra`), role `finder`, native call `136248d6b67c40259c404d700f50333e`.
- **Follow-up:** GPT-6.3 Astra (`gpt-6-astra`), same thread, role `continuation`, native call `0b09ded0fc774b4ba4a56aa4f7270637`, supplied the requested diff.
- **Verifier:** none; routine review, and local evidence plus repeatable tests settled every candidate.
- **Randomness / rigour:** routine.
- **Snapshot on this branch:** the implementation landed in `3495239`, the review fixes in `938557c` and `63be7a4`, and the register-scope wording in `6e654e8` and `5956b29`. The original finder read the pre-rebase change, whose code is equivalent to that sequence; the combined review covered both `year-end-blocking-checks` and `year-end-rerun-after-reject`. This file records the finding belonging to the blocking checks.

## Confirmed findings

### F1 — Non-depreciable assets blocked an otherwise valid year close

- **Severity:** must-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`is_fixed_asset_account`, fixed-asset reconciliation).
- **Claim / broken invariant:** The reconciliation included every asset account prefixed `10`, `11` or `13`, including land (`1100`) and advances/construction in progress (`1060`, `1190`), which the depreciation register cannot represent (the bundled policy has no non-depreciating class).
- **Evidence:** The bundled chart has `1060 Ennakkomaksut aineettomista hyödykkeistä`, `1100 Maa- ja vesialueet` and `1190 Ennakkomaksut ja keskeneräiset hankinnat`; the previous check treated their balances as register discrepancies. The regression test `non_depreciable_fixed_assets_do_not_block_the_year_close` confirms the accepted close, and now also checks the named warning for balances on those accounts.
- **Impact:** A company holding land or advances could not close its year with correct figures.
- **Fix (applied in `938557c`, wording in `6e654e8` and `5956b29`):** Exclude those three non-depreciable accounts from the register reconciliation, keep the check for depreciable fixed-asset accounts, and warn by account name when a balance remains on a fixed-asset account outside the register's scope. The guide says the register covers depreciable fixed-asset accounts.

## Dropped candidates

None for this issue.

## Coverage and residual risk

The finder and continuation read the issue text, the changed process code and tests, the CLI help and the guide pages. The caller ran the workspace test suite, clippy, the user-guide check, the error-catalogue tests and the regression tests. No independent verifier was called: this is a routine code review and local reproducible tests settled the claim. Residual risk: the fixed-asset account scope is expressed for the bundled chart's non-depreciable accounts; a future chart edition adding another non-depreciable fixed-asset account must extend that list with the account data.
