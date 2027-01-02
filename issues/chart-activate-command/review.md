# Review: chart-activate-command (first focused review)

Finder: GPT-6.3 Astra (`gpt-6-astra`), call `5bf8525bac4f401889329737fd4be82a`, role finder, `--task review`. A continuation on the same thread, call `c77c670238c24a92a516892f368aa594`, role continuation, reviewed the attached `git diff --no-ext-diff c40beed..8dfe10f` after the requested context. One earlier wrapper invocation (`a5f41d2ee80b4e46910d8c1b409a8a1d`) failed with exit 2 because the executable name was passed after `--`; it was a usage error, not a provider failure, and was corrected immediately.
Snapshot: head `f5db83d` (continuation `8dfe10f`) against base `feature/year-end` (`c40beed`), taskfleet run `01mayb5mptzsp4ce70adg0krbx`.
Risk: production bookkeeping — a wrong selection or stale publication could change figures or leave an unrecoverable selector; the review covered the activation/rollback slice, not the separate fresh-init default commit.

## F1 — Activation could change an opening-only source year

- **Severity:** must-fix. **Confidence:** high.
- **Location:** `crates/ledger/src/chart_change.rs` (`validate_proposed_state`).
- **Claim:** Proposed-state validation checked pins and account kinds but did not refuse selecting another edition for a year that is an opening-only external-cutover source; a later opening voucher could then split the source across editions.
- **Evidence:** Confirmed locally against `boundary_cutover` and the existing split-source test. The first fix guarded every opening-only year; the continuation on `8dfe10f` narrowed it correctly: the full cut-over predicate also requires nothing further back, so an earlier year with ordinary activity must not be treated as an opening-only source.
- **Fix:** `validate_proposed_state` now refuses selecting an edition that differs from all vouchers of a genuine opening-only source year (with no earlier posting-year activity and no kept period), while selecting the following year as the cut-over target remains allowed through the identity-mapping proof. Tests cover both the refusal and the allowed next-year cut-over, and that ordinary earlier-year activity is not misclassified.

## F2 — Dry-run and stale refusal could create optional stores

- **Severity:** should-fix. **Confidence:** high.
- **Location:** `crates/process/src/chart_change.rs`, `crates/ledger/src/lib.rs`, `crates/ledger/src/store/{sqlite_fiscal,sqlite_pii,fs_artifact}.rs`.
- **Claim:** Planning and stale approval called `Ledger::open`, which created directories and optional PII/artifact stores before the check; dry-run must write nothing.
- **Evidence:** Confirmed from `Ledger::open` and `SqlitePiiStore::open`. The first fix added `Ledger::open_read_only` with no PII/artifact creation and an immutable fiscal read; the continuation on `8dfe10f` found that the fallback for a non-empty WAL used ordinary read-only SQLite, which can still create a missing `-shm` file. That was corrected to refuse a non-empty WAL with a recovery action rather than open it.
- **Fix:** Chart planning, editions, publication prevalidation and post-publication reopen use `Ledger::open_read_only`, which validates the fiscal schema version and refuses a non-empty WAL without touching the home. Tests remove `masterdata/pii.sqlite` and `artifacts/` before dry-run and before a stale apply and assert the whole home tree is unchanged.

## F3 — Edition eligibility contradicted exact-retry behaviour

- **Severity:** should-fix. **Confidence:** high.
- **Location:** `crates/process/src/chart_change.rs` (`chart_editions`).
- **Claim:** `chart editions` marked both actions ineligible whenever any preflight blocker existed, while the mutation path deliberately allows an exact already-achieved retry without rewriting.
- **Evidence:** Confirmed by reading `chart_editions` and `chart_change`; fixed by applying preflight blockers per action only when that action is not already achieved. Continues to be covered by the new eligibility test during an active close-period run.

## Local checks and resolution

All three findings were confirmed and fixed. The continuation's two corrections (F1 narrowing to the full cut-over predicate and F2 refusing a non-empty WAL) were also confirmed locally and fixed in `70258823`. Focused tests run after the changes: `cargo test -p aggountant-ledger --test it chart_activate_command::`, `cargo test -p aggountant-process --test it chart_change::`, and `cargo test -p aggountant --test it chart_change_cli::`; all passed.

## Dropped candidates

None were returned by the finder. No praise or stylistic claim was treated as a finding.

## Coverage and residual uncertainty

Astra read the implementation, the binding plan and the prior slice results, and then the full diff in the continuation. It did not run builds or tests or inspect live homes. The review covered selector parsing/proof, planning and publication, rollback evidence, process preflight, CLI/help/error surfaces and the guide; the fresh-init default change was intentionally out of this snapshot and is covered by the final commit's own gates.
