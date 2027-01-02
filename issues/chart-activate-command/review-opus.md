# Review: chart-activate-command (independent second review)

Finder: Claude Opus (`claude-opus-5-6`), call `a7107c44c9de4b9d9d948e55062f714f`, role finder, `--task review`, fresh thread after the first review's fixes.
Snapshot: head `8dfe10f` against base `feature/year-end` (`c40beed`), taskfleet run `01mayb5mptzsp4ce70adg0krbx`.
Risk: production bookkeeping — selector changes must not silently change figures or lock a company out of its books; independent second check of the final activation/rollback diff (the separate fresh-init default commit is not in this diff).

## F1 — Dead runs blocked activation and rollback permanently

- **Severity:** must-fix. **Confidence:** high.
- **Location:** `crates/process/src/chart_change.rs` (preflight `!terminal` branch).
- **Claim:** Any `NeedsAttention` run was treated as active work. A duplicate `close-period` start leaves a run whose transition effect is rejected with no open gate and no command that ends it; a VAT return definitely rejected by Vero and later filed by another run also remains `NeedsAttention`. Either permanently blocks `chart activate`/`chart rollback`.
- **Evidence:** Confirmed locally: `Fold::status` maps a rejected effect to `NeedsAttention`; a second `start_close_period` after a sealed close leaves such a run; `unresolved_filing` already treats a definite rejection or a later filing as resolved. Fixed by blocking only live work: open gates, Running/Waiting runs, and for `file-vat` either an unresolved filing from the read-only ledger helper or a live effect; a close-year `SUPERSEDED_BY_ANOTHER_CLOSE` run with no gate is dead work; other workflows block only on open gates/live status/unknown outcomes or in-flight effects. Tests cover a duplicate close and a definite rejected VAT filing that also completes manually.

## F2 — Read-only opening skipped the schema version guard

- **Severity:** should-fix. **Confidence:** high on mechanism, not reachable with today's schemas.
- **Location:** `crates/ledger/src/store/sqlite_fiscal.rs` (`open_read_only`).
- **Claim:** Planning/publication used read-only open without checking `PRAGMA user_version`, so a database written by a newer schema (or an unmigrated older one) was not refused like normal open.
- **Evidence:** Confirmed locally; normal `open` runs `migrations::apply` and `check_version_range`, read-only did neither. Fixed by calling `check_version_range("fiscal", current, SCHEMA_VERSION)` and refusing a schema that needs migration before any query; test sets `user_version = 999` and proves dry-run refuses while the value stays unchanged.

## Re-check of the first review's fixes

- F1 (opening-only source year): confirmed fixed, later narrowed in `70258823` to the full cut-over predicate after the GPT-6.3 continuation found the earlier-year activity case.
- F2 (read-only planning): confirmed fixed, later narrowed in `70258823` to refuse a non-empty WAL instead of opening it through ordinary read-only mode.
- F3 (editions eligibility under blockers): confirmed fixed.

## Local verification and resolution

Both findings were confirmed locally and fixed in `70258823`. Focused tests run: `cargo test -p aggountant-process --test it chart_change::`, `cargo test -p aggountant-process --test it file_vat::a_definitely_rejected_filing_run_does_not_block_chart_preflight`, `cargo test -p aggountant-ledger --test it chart_activate_command::`, and `cargo test -p aggountant --test it chart_change_cli::`; all passed.

## Dropped candidates

None. No style or speculative hardening finding was raised.

## Coverage and residual uncertainty

Opus read the full diff and surrounding ledger/process implementation, selector rules, rollback evidence, approval hashing, publication stops, guide/help/error text and tests; it did not run builds/tests or compare the Finnish guide line by line, and found no further defect in those areas.
