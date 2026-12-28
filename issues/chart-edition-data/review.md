# Review: chart edition data (slice 1)

Finder `gpt-6-astra`, call `603d218b07e54923b94afe6260ebca89` (wrapper attempt `d584372d47004175aa2479612dac52d3`), reviewed commit `3b54480` against `feature/year-end`. One earlier wrapper invocation failed before reaching a model (usage error, no call ID). No verifier was called: this was a routine review and local evidence confirmed every candidate; the three confirmed findings were fixed before landing.

Risk reviewed: frozen edition A and prepared edition B must not alter existing homes, select the new edition, or let a proof/compatibility defect through. Scope inspected: the complete diff `feature/year-end..3b54480` plus the mapped statement, VAT/settlement and masterdata code it uses. No builds or tests were run by the finder.

## F1 — Upgrade installs a sidecar despite detecting a conflict

**Must-fix · High confidence · CONFIRMED**

Location: `crates/ledger/src/store/git_masterdata.rs` (`upgrade` sidecar planning/apply).

The planned conflict check was stored in `check`, but `apply` published the sidecar anyway and then replaced `check` with the reopen result. A home with an already valid A selection, a B snapshot and company-approved B root roles but no B sidecar could open before upgrade; if those roles disagreed with the frozen sidecar, upgrade installed the sidecar and made every later open fail.

Local evidence: reproduced in `conflicting_home_role_table_blocks_sidecar_install_without_breaking_old_selection` (`crates/ledger/tests/it/chart_edition_data.rs`). Fix: compute the root-table conflict before publishing; mark a conflicting missing sidecar `Unavailable` with its reason and do not write it. The existing selection keeps opening and the conflicting home table is left untouched.

## F2 — Balance-only legacy homes acquire a new retained-role requirement

**Should-fix · High confidence · CONFIRMED**

Location: `crates/ledger/src/lib.rs` (`fiscal_year_data` prior-year opening hash).

When no prior income or expense needed a result rollover, the old path still used the legacy whole-file evidence hash. The new `None` branch asked for a retained-earnings role even when no result needed transferring, so a company-chart home with a sealed balance-only prior year lost its next-year opening even though nothing was rolled.

Local evidence: reproduced in `balance_only_prior_year_on_company_chart_keeps_legacy_role_hash` (`crates/ledger/tests/it/chart_edition_data.rs`). Fix: resolve the retained role when a result rolls, but keep the legacy evidence hash for a balance-only prior year whose chart has no legacy or sidecar role definition.

## F3 — The production PMA preservation check compares the policy with itself

**Should-fix · High confidence · CONFIRMED**

Location: `crates/domain/src/statements/pma.rs` (`verify_chart_extension`).

The production entry point passed `policy()` as both source and destination, so the old-mapping, refusal, contra/opposite, maturity and row-definition comparisons were tautological. Moving an old account between compatible rows in the bundled PMA data would have changed A's historical output without being refused by the proof.

Local evidence: the mutation tests changed an independent destination clone but did not exercise the production source. Fix: freeze the pre-extension A policy in `crates/domain/data/pma-rows-a.json` and compare the current `pma-rows.json` against that data; the pma proof tests now use the frozen A source. Moving an old mapping or changing a maturity term now fails the production path.

## Dropped candidates

None. The finder raised three candidates and all three survived local checks.

## Coverage and residual risk

The finder's context request asked for the git diff and status; the host verified the commit range (`feature/year-end..3b54480`) locally and the findings were reproduced against the code. Not reviewed: the later slice's selector/activation commands, which this slice explicitly does not build, and whether a future edition's additional account mappings are economically appropriate beyond the cited PMA rows and plan table. The current 19 mappings were checked locally against `pma-rows.json` and PMA 1753/2015; no disagreement with the plan table was found.
