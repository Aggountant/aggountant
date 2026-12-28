# Result: chart per year reads (slice 2)

Every accounting reader and writer now selects the chart of the posting date or
fiscal year, or the exact version pinned by a sealed voucher. `chart_version`
accepts the legacy single full version and a strict v2 per-fiscal-year schedule
`{schema_version:2, base, changes:[{year,start,version}]}`. No command creates a
selection; tests build scheduled homes by hand.

## What changed

- `crates/ledger/src/store/git_masterdata.rs`: strict v2 selector parsing
  (unknown fields, duplicate fields, bad JSON, base/bootstrap equality, full
  versions, reviewed forward-successor chain, strictly later years/starts),
  snapshot and frozen sidecar material checks, effective role tables combining
  the root tables with selected-history sidecars by exact version, and proof of
  every selected adjacent edge from installed snapshots and actual role tables,
  including home overrides. `home upgrade` reads both formats, stages only
  missing material, never rewrites `chart_version`, and reports base version
  and schedule separately.
- `crates/ledger/src/lib.rs`: `chart_for_year`, `chart_on`, `chart_at_version`,
  `chart_list --at` posting-date selection (bare list stays single-edition
  only), calendar-boundary validation on open and before `define_fiscal_year`,
  v2 pin-chain and account-on-pin validation on open/verify, dated validation,
  warnings, sealing, VAT expansion/roles, exact-version lookups, replay on the
  original pin before comparing a fresh approval, dual-chart adjustment
  attribution, presentation selection in `fiscal_year_data`, and target-version
  opening role evidence.
- `crates/ledger/src/reports.rs`, `journal_export.rs`, `bank_event.rs` and
  `crates/cli/src/bank_import.rs`, `crates/import/src/lib.rs`: dated/selected
  reports and traces, journal names from each voucher's original pin,
  per-entry bank import selection by accounting date, ordered event-key/version
  binding in the preparation hash, booked entries and bindings on original
  pins, and candidate kinds across covered editions with conflict refusal.
- `crates/process/src/{capture_receipt,close_period,close_year,lib,vat_reconciliation}.rs`:
  capture expansion and stale-approval/replay handling on the posting-date or
  committed pin, close-period and close-year selection and policy, warnings,
  asset checks, previews, gates, archives and recomputation, exact-pin VAT
  reconciliation with a checked account-kind union, dual-chart adjustment seal
  checks, and previous-year comparisons resolved from the previous year's own
  chart selection and pinned policy.
- `crates/domain/src/statements.rs`: comparison row layout resolves the pinned
  policy rather than today's default. `crates/domain/src/vat/{roles,reconcile}.rs`:
  exact-version table merging.
- CLI help (`chart list`, `voucher draft/validate/seal`, `capture-receipt`),
  user guide (fi/en upgrade and glossary), error catalogue, `CHANGELOG.md`,
  generated reference README and `crates/ledger/AGENTS.md` updated with the
  selector, dated reads, upgrade reporting and removed/replaced JSON fields.

## How verified

- `scripts/ci-local.sh` passed on the final tree through the shared build
  queue: fmt, clippy, cargo-deny, stable and MSRV 1.89 builds and all tests,
  and the user-guide check including the site build and practice month.
- New ledger tests cover selection by fiscal start, strict selector rejection
  (bad JSON, duplicate/unknown fields, base mismatch, unreviewed pair),
  missing role/snapshot and upgrade fill, pre-schedule fence, legacy single
  version reading old pins vs v2 pin-chain refusal, short/extended/skipped
  fiscal years, calendar redefinition refusal before commit, backdated seals,
  original-pin replay vs stale approval and changed-source conflict, boundary
  extension after January use, mixed-edition VAT, shared-id attribution to A
  and B-only attribution refusal, prior-close opening evidence and unchanged
  earlier-year bytes, cut-over reconstruction and split-source refusal, B-only
  accounts through report traces and journal names, and a New Year bank batch
  with replay.
- New process tests cover close-year selection/warnings/asset checks/gates and
  archive provenance, previous-year comparison across two chart editions,
  shared-account adjustment posting in B attributed to A, B-only
  adjustment/correction refusal before sealing, and extending B into an open
  prior year after January use to close under B with an attributed tax
  adjustment. Capture replay vs stale approval and mixed-pin VAT reconciliation
  tests are included.
- New CLI tests cover a statement spanning two editions with preparation hash
  binding and atomic overlapping replay, and dated `chart list` with bare-list
  refusal and upgrade base/schedule reporting.
- Reviews: first focused `/llm-review` with GPT-6.3 Astra (call
  `d9bf1a9946424d2c967b88bf8b15337d`) found F1, a missing proof of selected
  edges against home role overrides; fixed with `verify_selected_edges` and a
  regression test. Independent second `/llm-review` with Claude Opus (call
  `0e8765d45ef04f9b919ec7609c03c3b1`) found three should-fix items: legacy
  single-version read lockout (fixed by v2-only pin-chain checking), an
  unaudited `MASTERDATA_CORRUPT` on schedule-refused fiscal-year definitions
  (fixed as audited `FISCAL_YEAR_CONFLICT`), and stale help/changelog wording
  and removed JSON fields (fixed). Reports and assessments are in `review.md`,
  `review-opus.md`, `assessment*.md/json`; model calls were recorded with
  receipt `2026-12-28-llm-review-chart-per-year-reads-review`.

## Not included

No selection-creating, activation, rollback or `chart editions` command and no
activation preflight (slice 3); no fresh `init` default change to B; no SIE4
producer; no schema migration; no change to sealed vouchers, sealed year
openings or earlier years' figures, hashes or archive bytes.

## Decisions for later review

- **Legacy single-version `chart_version` keeps its old pins readable until
  conversion.** Open/verify check pin-chain membership only when
  `chart_version` is a v2 document (including v2 with empty changes after
  undo); a legacy single-version home with an installed older snapshot and a
  voucher pinned to it still opens and verifies. Alternative: enforce the v2
  chain on every home. Rejected because the plan says to refuse conversion for
  unexplained legacy pins while keeping legacy reads available; slice 3 owns
  the conversion preflight.
- **Selected edges are proved against installed snapshots and effective role
  tables, not only the bundled pair.** Alternative: keep the slice-1 bundled
  proof and validate each installed table alone. Rejected because an approved
  A-only role override (for example a liability settlement account) would pass
  open while B silently used the bundled roles; the proof now rejects the
  incompatible selection without rewriting the override.
- **Effective role tables combine root tables with selected-history sidecars
  only, by exact version.** Alternative: merge every installed sidecar.
  Rejected because `init` and `upgrade` stage B before selection; staged
  material must not change A's effective roles or make B selectable, while open
  still validates installed sidecars against the registered editions.
- **A schedule-refused fiscal-year definition is an audited
  `FISCAL_YEAR_CONFLICT`, not `MASTERDATA_CORRUPT`.** Alternative: keep the
  masterdata error from the shared boundary check. Rejected because the
  masterdata is intact and refusing a definition is a refused write that must
  be recorded; open and verify still report corrupt selectors as
  `MASTERDATA_CORRUPT`.
- **Boundary checks compare actual fiscal-year starts, not year arithmetic.**
  Alternative: derive starts from the year label. Rejected because non-calendar
  and 18-month years label by ending year and can skip labels; the schedule
  stores the actual start and open/define compare it with `FiscalCalendar`.
- **Bank imports select each new entry by its accounting date and bind the
  ordered event-key/version pairs in the preparation hash; booked entries and
  bindings stay on their original pins.** Alternative: one statement-wide
  chart version. Rejected because one statement can span the New Year boundary;
  the per-entry index also keeps exact duplicate observations and old replay
  identities stable.
- **The preparation hash label stays `v1` with per-entry chart versions, and
  the dry-run reports `chart_version` per voucher rather than one top-level
  field; `home upgrade` reports `base_chart_version` and `chart_schedule`
  instead of `active_chart_version`.** Alternative: keep the old top-level
  fields. Rejected because a multi-edition statement or schedule has no one
  active chart; old approvals are safely refused rather than misapplied, and
  the removals are named in the changelog.
- **Previous-year comparison uses the previous year's own `fiscal_year_data`
  chart and pinned statement policy; comparison row order resolves the pinned
  policy.** Alternative: use the closing year's selection or today's KPA
  policy. Rejected because a sealed prior year must reproduce from its own
  edition and layout; the cross-edition test verifies the comparison is
  `sealed` rather than spuriously reclassified.
- **Adjustment accounts are checked against both posting and target charts
  before sealing, and again at attribution.** Alternative: enforce only at
  attribution. Rejected because the plan requires corrections and recovery to
  refuse a chart-only account by name before sealing an adjustment that could
  not belong to the closing year.
- **`Ledger::chart_version()` remains as a legacy accessor returning the
  bootstrap base version.** Alternative: remove it. Kept temporarily for
  existing callers and tests, but no production accounting code calls it; new
  code uses `chart_for_year`/`chart_on`/`chart_at_version`. A later cleanup can
  remove it once external fixtures stop naming it.
- **Bare `chart list` on a multi-edition home fails with
  `CHART_SELECTION_REQUIRED` and names `--at`.** Alternative: default to base
  or latest. Rejected because either would misstate the chart for a posting
  date; the error code is documented in both languages.
