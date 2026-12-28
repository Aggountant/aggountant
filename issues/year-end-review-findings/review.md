# Review: year-end review findings

Two reviews were run on the final change, in order. The first was GPT-6.3
Astra; after its fixes, an independent second review was run with Claude Opus.

## First review (GPT-6.3 Astra)

- **Finder:** GPT-6.3 Astra (`gpt-6-astra`), role `finder`, native call `232f4c4819fb42e7a108263c6a94444a`.
- **Continuation:** same thread, role `continuation`, native call `7ad130d98ff2422e893807bf6a0bb4fc`, supplied the requested diff `10c8c85..d4f2473` and the fixes in `cf6fe06`.
- **Snapshot:** the diff from `10c8c85` to `d4f2473` (hand-kept-assets proposal `666b0d9` plus `c31cfa8` and the review-record split), then `cf6fe06`.
- **Verifier at this stage:** none; routine finder plus local evidence and tests. The second independent review below is the mandatory gate for sealed figures.

### F1 — Previously sealed straight-line depreciation could not be replayed after the cent-remainder fix

- **Severity:** must-fix; confidence high.
- **Location:** `crates/domain/src/closeyear.rs` (`compute_depreciation_with_rounding`), `crates/process/src/close_year.rs` (`reconcile_existing_depreciation`).
- **Claim / broken invariant:** An unchanged rerun must reuse an already sealed depreciation voucher even when the current calculation changed.
- **Evidence:** A last straight-line year of €1,000.04 at 10 % was sealed by an older build at €100.00; the new remainder rule computes €100.04. Reconciliation tested only the new amount and +€0.01, and `legacy_depreciation_line` reused the new remainder rule, so the sealed €100.00 could not match. The continuation confirmed the defect was in the reviewed change.
- **Impact:** A rejected pre-upgrade close on the last plan year had no way through.
- **Fix (applied in `cf6fe06`):** Reconcile against the historical calculations without remainder absorption, under both truncation and the old half-up rounding, using the complete draft request hash. Test `an_already_sealed_straight_line_last_year_without_remainder_is_replayed` covers the replay.

### F2 — Stating the closing value disabled restoration of a legacy penny depreciation

- **Severity:** must-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`plan_asset_year` dropping the class, `reconcile_existing_depreciation`).
- **Claim / broken invariant:** The documented `book_value_end` remedy must work for an already sealed depreciation that now truncates to zero.
- **Evidence:** With `book_value_end` the register stores the class as absent before reconciliation reconstructed the historical input, so the sealed €0.01 line on a €0.02 asset could not be restored; the register value was also overwritten if restored. The continuation confirmed it.
- **Impact:** The stated-value and reversal remedies for that legacy voucher were blocked by an unplanned voucher.
- **Fix (applied in `cf6fe06`):** Recover the effective class from the input or opening register before the drop, and preserve an explicitly stated closing value when restoring the line. Test `a_legacy_zero_depreciation_can_be_replayed_with_a_stated_closing_value` covers both keeping €0.01 and reversing to €0.02.

No additional candidate was found in the supplied diff; the continuation noted it verified statically and did not run tests.

## Independent second review (Claude Opus)

- **Reviewer:** Claude Opus (`claude-opus-5-6`), role `verifier`, native call `35f571d9e30f4e978c14c84a50116b4a`.
- **Coverage:** full final diff `10c8c85..cf6fe06` for crates, docs, skills and CHANGELOG; the reviewer also ran probe tests in a scratch copy (452 domain tests and 324 process tests passed on that snapshot) and did not change the worktree.
- **Outcome:** five confirmed findings, all fixed in `1b030c9`; none left a wrong balance or register total, but one was a sealed note mismatch and the rest were instructions or a warning that did not hold.

### F3 — A reversed computed depreciation was still described in the sealed notes

- **Severity:** must-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`build_liitetiedot`).
- **Claim / broken invariant:** Sealed depreciation notes must match the books; a line kept only to replay a voucher and then reverse it is not a class method actually depreciating the asset.
- **Evidence:** Following the documented reversal remedy sealed `depreciation_notes` naming `koneet-ja-kalusto` at 25 % even though the computed voucher had been fully reversed and the register stored the asset without a class.
- **Impact:** The archive's notes state a depreciation method the company did not use.
- **Fix (applied in `1b030c9`):** Skip a note when the run's register stores the asset without a class; old runs without a register keep the previous behaviour. Tests `a_wrong_depreciation_sealed_by_a_rejected_run_is_reversed_and_the_year_closes`, `an_already_sealed_old_rounding_adjustment_has_a_way_through` and `a_mistyped_opening_value_sealed_by_a_legacy_run_has_a_way_through` assert the archive notes.

### F4 — The guide told users to register land, which the close then refused

- **Severity:** should-fix; confidence high.
- **Location:** `docs/user/{en,fi}/tasks/year-end.md`, `docs/user/{en,fi}/reference/status.md`, `crates/cli/src/input_help.rs`, and the `asset-register-mismatch` guidance in `crates/process/src/close_year.rs`.
- **Claim / broken invariant:** A documented input must work literally.
- **Evidence:** Following step 4 and giving a classless land asset on `1100` made the start fail with ledger 0.00 against register 10 000.00; the comparison excludes `1060`, `1100`, `1190` and `12xx` from the ledger side but counts every register asset.
- **Impact:** A company with land or investments could not start the close after following the guide.
- **Fix (applied in `1b030c9`):** Say in the guide, status, input help and blocker guidance that land, advances and investments (`1060`, `1100`, `1190`, `12xx`) are outside the register and are not given in `assets`.

### F5 — `CLOSE_YEAR_ADJUSTMENT_CHANGED` still recommended a remedy that failed

- **Severity:** should-fix; confidence high.
- **Location:** `docs/user/{en,fi}/reference/error-codes.md`, `docs/user/{en,fi}/tasks/year-end.md`, `skills/close-year/SKILL.md`.
- **Claim / broken invariant:** Every message naming a remedy must name one that works.
- **Evidence:** The runtime message was corrected, but five documentation places still said to give the difference as a new depreciation. Adding a second asset for the difference was refused by the register comparison.
- **Impact:** An agent following the catalogue or skill moved from one refusal to another.
- **Fix (applied in `1b030c9`):** State the same working difference remedy everywhere: a new accrual or correction; for a depreciation, reverse it, book the right amount as corrections and state `book_value_end`.

### F6 — The reversal remedy failed for a sealed run that used too low an opening value

- **Severity:** should-fix; confidence high on behaviour, medium on likelihood.
- **Location:** `crates/domain/src/closeyear.rs` (`check_book_value_end`), the unplanned-voucher and changed-adjustment messages in `crates/process/src/close_year.rs`, `crates/cli/src/input_help.rs`, and the guide and skill.
- **Claim / broken invariant:** A rejected run's sealed adjustment must have a way through that works as written.
- **Evidence:** A legacy run could seal €2 000.00 from a typed €8 000.00 opening value when the books held €10 000.00. Stating the true €9 000.00 closing value was refused as above `book_value_start`; stating a value below it stored the wrong opening.
- **Impact:** After upgrading, the user could not both reuse the sealed voucher and state the true closing value.
- **Fix (applied in `1b030c9`):** Document and name the route: give the old asset unchanged with `book_value_end` 0.00, reverse its voucher, and give the real asset under a new `asset_id`. Test `a_mistyped_opening_value_sealed_by_a_legacy_run_has_a_way_through` follows it literally.

### F7 — A fully written-off carried asset warned every later year

- **Severity:** should-fix; confidence high.
- **Location:** `crates/process/src/close_year.rs` (`close_year_warnings_for`).
- **Claim / broken invariant:** `CLOSE_YEAR_ASSET_NOT_DEPRECIATED` should mean depreciation may be missing, not that a zero-value asset has nothing left to depreciate.
- **Evidence:** A carried classless asset whose value was already 0.00 produced the warning at every later gate.
- **Impact:** A persistent false warning hid real omissions.
- **Fix (applied in `1b030c9`):** Exclude an asset whose opening book value is zero; test `a_fully_depreciated_carried_asset_gives_no_depreciation_warning` covers the next year.

## Dropped candidates

None. The first finder's two candidates and the second reviewer's five candidates were all confirmed locally and fixed; no speculative hardening or style item was carried.

## Coverage and residual risk

Local checks covered the domain, process, ledger and CLI tests, the built binary in fresh synthetic homes for the three hand-kept-asset cases and the warning paths, the user-guide check including the site build and practice month, and the full local gate (`scripts/ci-local.sh`). The second reviewer ran probe tests in a scratch copy on its snapshot. Residual risk: a future chart edition or asset policy could add an account or class the current scope lists, and this review did not re-audit the older statement layout outside the changed rows; the legacy KPA layout is untouched and its tests pass.
