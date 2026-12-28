# Review: chart-per-year-reads (first review)

Finder: GPT-6.3 Astra (`gpt-6-astra`), call `d9bf1a9946424d2c967b88bf8b15337d`, role finder, `--task review`.
Snapshot: head `81059a513aa833a5b6176608443d6cf4e8b38a7e` against base `feature/year-end` (taskfleet run `01may889p0eevxjp0zmp769ptx`).
Risk: production bookkeeping — a wrong chart or role proof can silently produce wrong figures; the whole diff routes all readers/writers through a per-year chart selection.

## Finder report

## F1 — Selected edges are not proved against the home’s actual roles

- **Severity:** must-fix
- **Confidence:** high
- **Location:** `crates/ledger/src/store/git_masterdata.rs:505–520` (`open_unhinted`); corresponding upgrade validation at `:795–814`.
- **Broken invariant:** A selected successor must preserve the predecessor’s actual account-role semantics, including company-approved root-table overrides—not merely the bundled predecessor’s semantics.
- **Evidence:** `prove_registered_editions()` supplies bundled source roles to `verify_additive_edition` (`:1506–1580`). The open path subsequently validates installed tables individually, but never proves the selected edge using those tables. `check_role_table_conflicts()` compares root and sidecar entries only for the **same version** (`:1447–1497`), so an A-only root override is not compared with B. Such overrides are supported: `crates/ledger/tests/it/masterdata.rs:283–295` accepts A settlement accounts `["1910", "2740"]`, whereas bundled B uses `["1910", "1920"]`.
- **Realistic failure:** That home can select B and open successfully. A new VAT settlement posted through its established tax account 2740 is then classified as untagged rather than a settlement under B, producing an unreconciled VAT preview. The supposedly additive selection silently changed an existing account’s role. Differing valid VAT root roles escape the same compatibility check.
- **Cheapest disproof:** Show that opening the existing liability-settlement fixture after adding the A→B schedule rejects the differing settlement sets. No cross-version check capable of doing so appears in the inspected path.
- **Smallest plausible fix:** After combining effective tables, run the existing `verify_additive_edition` proof for every selected edge using installed snapshots and the home’s effective source/destination roles. Reuse that check in upgrade’s planned validation. Reject incompatible overrides; do not overwrite them.

## Dropped candidates

- Mixed-pin journal names: reviewed successors preserve existing names and kinds.
- Quarter-start chart selection: existing close guards reject quarters spanning fiscal years.
- Replay bypassing stale chart approval: confined to matching committed requests and source fingerprints; fresh writes still check selection.

## Coverage

Read the complete supplied diff, parent plan, and relevant selector, role-proof, replay, reporting, comparison, and reconciliation code and tests. Searched production Rust code for remaining undated chart/policy calls. No files modified; no builds or tests run.

## Local verification and resolution

F1 was confirmed locally: `verify_additive_edition` was called on the bundled A -> B pair only, while an A-only approved root role override (for example settlement accounts `1910, 2740` instead of bundled `1910, 1920`) was not compared with the selected B sidecar. Fixed by adding `verify_selected_edges`, which proves every selected adjacent edge from the installed snapshots and effective role tables, including home overrides, on open and in upgrade planning, and a regression test in `crates/ledger/tests/it/chart_per_year_reads.rs`. No dropped candidate required action.
