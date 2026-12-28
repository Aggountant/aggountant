# Review: chart-per-year-reads (independent second review)

Finder: Claude Opus (`claude-opus-5-6`), call `0e8765d45ef04f9b919ec7609c03c3b1`, role finder, `--task review`, fresh thread after the first review's fix.
Snapshot: head `88f501861fba3dccdf907a2ff33495013cede475` against base `feature/year-end` (taskfleet run `01may889p0eevxjp0zmp769ptx`).
Risk: production bookkeeping — a wrong chart or selector can silently produce wrong figures; independent check of the full final diff.

## Finder report

I'll read the diff and the surrounding code.I read the whole diff and followed the routing through the ledger, process, import, CLI and domain code. There are three should-fix findings and no must-fix. I found no path in this slice where a selected chart silently produces wrong figures. I ran no builds or tests, so every conclusion comes from reading.

## CPY-1: Opening refuses legacy single-version homes that have older pins

- **Severity:** should-fix. It becomes must-fix if any live home has more than one pinned chart version.
- **Confidence:** high on the behaviour, low to medium that such a home exists.
- **Location:** `crates/ledger/src/lib.rs:533-535` (`Ledger::open`) and `:699` (`validate_sealed_pins`).
- **Broken invariant:** The activation plan says that a legacy home with pins outside the chain must be refused *conversion*, with the voucher and version named, and then "Keep legacy reads available."
- **Evidence:**
  - `open` runs `validate_sealed_pins` even when `chart_version` is the old single-version format.
  - For that format, `selection_chain_for_year` returns only `[base]`, so any voucher pinned to an earlier installed snapshot gives `MASTERDATA_CORRUPT`.
  - The base branch opened such a home. `fiscal_year_data` still resolves each voucher by its pin and says "Additive/rename-only chart evolution is safe" (`lib.rs:1579`).
  - `home upgrade` cannot reveal the problem. Its check calls only `GitMasterDataRefStore::open`, so it reports `masterdata_opens: true`. The upgrade guide lists that as a completion check, along with `voucher verify`.
- **Failure mode:** A home whose chart was once replaced by hand, with both snapshots and roles kept, upgrades its binary. `home upgrade` reports success, then every ledger command fails, including `voucher list`, `voucher verify` and reports. The error hint suggests running the upgrade again or restoring files, and neither helps.
- **Cheapest disproof:** `SELECT DISTINCT chart_version FROM vouchers` returns only the base version in every live home. This is plausible, because the guide says company charts cannot be imported.
- **Smallest fix:** Have the masterdata store record whether the selector was a v2 document. Enforce chain membership in `open` and `verify` only for v2, including v2 with empty `changes`. Slice 3 can then run the same check as its conversion preflight. Add a test with a legacy home holding two pins.

## CPY-2: A fiscal-year definition refused by the schedule is unaudited and reported as corruption

- **Severity:** should-fix
- **Confidence:** high
- **Location:** `crates/ledger/src/lib.rs:1826-1830` (`define_fiscal_year`), using the error from `:678` (`validate_selection_against_calendar`).
- **Broken invariant:** Refusing a definition because it conflicts with recorded state is a refused write. It should be logged and given a code that describes the request.
- **Evidence:**
  - The new check returns before the store is called, so no rejection row is written.
  - The equivalent refusals in `sqlite_fiscal.rs:1293-1376` (a moved voucher, a changed recorded year) return `FISCAL_YEAR_CONFLICT` and call `insert_rejection`.
  - The new refusal returns `MASTERDATA_CORRUPT`. The guide explains that code as missing or inconsistent files and advises `home upgrade` or restoring from version control.
  - The new test asserts `MASTERDATA_CORRUPT`, so it locks in the wrong code.
- **Failure mode:** A home selects B from 2027-01-01, and the user defines a fiscal year of 2026-07-01 to 2027-06-30. The refusal is correct and the masterdata is intact. The agent is still told to repair or restore it, and the rejection log has no record.
- **Cheapest disproof:** A rejection row appears after the call in `calendar_redefinition_that_moves_a_selection_boundary_is_refused_before_commit`. That test could also assert `rejection_count()`.
- **Smallest fix:** In `define_fiscal_year`, map this failure to `FiscalYearConflict` and record it with target `fiscal:year-definition:<start>`. Keep `MASTERDATA_CORRUPT` for `open` and `verify`. Update the test's expected code.

## CPY-3: Command help and the changelog do not match the new behaviour

- **Severity:** should-fix (low)
- **Confidence:** high
- **Location:** `crates/cli/src/input_help.rs:44-46, 67, 82, 102-104, 126, 176` and `CHANGELOG.md:44-55`. The JSON changes are at `crates/cli/src/home.rs:100-101` and `crates/cli/src/bank_import.rs:403-411`.
- **Broken invariant:** Help and guide text change together with the command. A removed JSON field is announced to its consumers.
- **Evidence:**
  - **Help:** `voucher draft`, `validate` and `seal` still say accounts come from "the active chart". `draft` and `seal` tell the agent to run a bare `chart list`, which returns `CHART_SELECTION_REQUIRED` on a scheduled home. `validate` now checks the chart selected by `posting_date`.
  - **JSON:** `home upgrade` dropped `active_chart_version`. `import camt seal --dry-run` dropped its top-level `chart_version` and now reports it per voucher. The changelog mentions neither removal, although it describes the new upgrade reporting.
- **Failure mode:** An agent following `voucher seal --help` on a scheduled home gets an error. Choosing an arbitrary `--at` date to get past it can list accounts that are invalid for the posting date. A script reading either removed field gets null.
- **Cheapest disproof:** The help text is replaced elsewhere before release, or neither field was in 0.3.0 output.
- **Smallest fix:** Say "the chart selected by `posting_date`" and show `chart list --at <posting_date>`. Add one changelog sentence naming the two removed fields and their replacements.

## Dropped candidates

- **`snapshot_hash` uses the period's first day:** safe, because active quarters are allowed only in calendar years and fiscal years start on the first of a month.
- **Early replay in `seal_with_provenance`:** its fingerprint and request-hash rules match the store's, and bound bank keys still resolve through `idempotency`.
- **A partly sealed year-end close with a B-only account:** pending figures are projected on the target year's chart before the approval is recorded. Corrections are checked against both charts before sealing.
- **A split opening source now returns an error:** the code is still `PERIOD_NOT_SEALED`, so existing callers behave the same.
- **A hand-written boundary covering a sealed year:** `open` accepts it, but the plan assigns that refusal to activation. Slice 3 must include it.
- **`Ledger::chart_version()` still returns the base version undated:** I found no production caller. Removing it would prevent future misuse.
- **`open` now reads every voucher and clones the account list for each:** this is a real cost, but I have no measurement showing a problem.
- **The import preparation hash changed under the same `v1` label:** an old approval is refused, not misapplied.

## Coverage

- **Selector and masterdata:** parsing, duplicate and unknown fields, the successor chain, the old-reader fence, sidecar merging, edge proof, and upgrade planning and apply.
- **Ledger:** open, verify, seal, replay, validation, attribution, openings and cut-over, monthly reports and journal export.
- **Import and VAT:** bank batches across New Year, receipt capture, and reconciliation of mixed pins.
- **Period and year close:** warnings, asset checks, previews, gates, recomputation and archive provenance. Previous-year comparisons correctly use the previous year's own chart and policy.
- **Undated lookups:** I searched non-test code. The remaining ones are the guarded bare `chart list`, `init`, and recognition of the older statement layout.
- **Not covered:** live homes and the slice 3 activation commands. I only skimmed the Finnish guide text, through the diff.

## Context request

- **Kind:** clarification
- **Need:** Does any live or supported home have vouchers pinned to a chart version other than its current `chart_version`? The query under CPY-1 answers this.
- **Why:** If yes, CPY-1 is a must-fix, because the upgrade locks that company out of its books. If no, it only guards against a hand-made state and could move to slice 3. I cannot see live homes from this repository.

## Local verification and resolution

- CPY-1: confirmed against the plan's "Keep legacy reads available" rule. Fixed by tracking whether `chart_version` is a v2 selection document; open/verify check sealed pins against the selection chain only for v2 (including empty changes), while legacy single-version homes keep opening and verifying. Regression test added for both legacy old pins and a v2 pin outside its chain.
- CPY-2: confirmed. `define_fiscal_year` now returns audited `FISCAL_YEAR_CONFLICT` when the proposed calendar moves or skips a selection boundary, instead of unaudited `MASTERDATA_CORRUPT`; the test asserts the rejection was logged.
- CPY-3: confirmed. `voucher draft/validate/seal --help` and `capture-receipt record --help` now name the chart selected by `posting_date` and show `chart list --at <posting_date>`; `CHANGELOG.md` names the removed `active_chart_version` and top-level import `chart_version` fields with their replacements.
- Context request: no live homes are inspectable from the repository; the plan's explicit legacy-read rule settles the fix direction, so it did not block correction.
