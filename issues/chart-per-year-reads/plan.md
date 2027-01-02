# Implementation plan: chart-per-year-reads

Slice 2 of `issues/bundled-chart-edition-activation/plan.md`. No command creates
a selection; tests write the v2 `chart_version` schedule by hand.

## Inventory of chart and policy readers

Every place that reads the chart, its kinds, VAT/settlement roles or a statement
layout policy, and the date or pin it must use. `close_year.rs` and
`statements*` are updated on top of `year-end-comparatives`.

### Selector and snapshot masterdata

| Place | Current undated read | Selection / pin |
|---|---|---|
| `ledger/src/store/git_masterdata.rs` `read_active_chart` | reads one base version from `chart_version`; compares with bootstrap | parse legacy single version or strict v2 schedule `{schema_version:2,base,changes:[{year,start,version}]}`; base equals recomputed bootstrap; unknown fields, duplicate keys, bad JSON, bad chain refused |
| `git_masterdata.rs` `open` | validates roles only for base version | validate every change snapshot + metadata; require base snapshot; combine home role tables and selected-history sidecars by exact version, refusing conflicts; boundaries against fiscal calendar in `Ledger::open` |
| `git_masterdata.rs` `upgrade` | reports `active_chart_version` | report base and schedule separately; stage missing snapshots/sidecars for both formats; validate planned selection |
| `MasterDataRefStore` trait | `chart_version()`, `list_accounts()`, `account_exists()` undated | replace with base version, schedule changes, exact `list_accounts_at(version)`; no undated accounting lookup |
| `ledger/src/lib.rs` `Ledger::open` | no calendar/schedule validation | validate each `(year,start)` against `FiscalCalendar::year` (missing/moved boundary), validate sealed pins are posting-year selection or predecessor and each used account exists on its pin |
| `ledger/src/lib.rs` `define_fiscal_year` | no selector check | validate schedule against proposed calendar before commit |
| `ledger/src/lib.rs` `verify` | chain only | also validate selector boundaries, sealed pins vs posting-year selection/predessor, and accounts on pins |
| `ledger/src/lib.rs` `chart_list` | ignores `at`; always base | `None` keeps single-edition legacy read, refuses multiple editions; `Some(date)` selects by posting date |
| `ledger/src/lib.rs` new `chart_for_year` / `chart_on` | — | return selected version and accounts together; last change at/before fiscal start else base |

### Posting, validation, VAT and approval

| Place | Date or pin |
|---|---|
| `ledger/src/lib.rs` `validate`, `validate_seal`, `untagged_vat_warnings` | `draft.posting_date()` selection; warnings use that exact chart's accounts |
| `ledger/src/lib.rs` `seal_with_provenance`, `check_seal_content` | fresh seal selects by `draft.posting_date()`; replay of a committed natural key stays on its original pin before comparing a fresh chart approval; changed requests conflict |
| `ledger/src/lib.rs` `draft_deductible_vat`, `derive_vat_filing_figures`, `vat_role_table`, `settlement_role_table` | exact chart version passed in; role tables combine selected-history sidecars |
| `ledger/src/lib.rs` `attribute_adjustment` | check voucher accounts against both posting-year and attributed-year charts; B-only account cannot attribute to A; projection redating keeps original pin |
| `ledger/src/lib.rs` `fiscal_year_data` | presentation selection for `year`; prior vouchers resolve by pin; roll result and opening evidence hash by target version |
| `ledger/src/lib.rs` `close_package_hash_for_year` | selection and selected KPA policy from `fiscal_year_data` |
| `process/src/capture_receipt.rs` | VAT expansion/validation by `proposal.posting_date()` selection; stale approval checked against selected chart, exact replay on original pin |
| `ledger/src/bank_event.rs` | each new entry selected by `draft.posting_date()` (accounting date); booked entries/bindings on original pins; per-entry version in provenance and build body; warnings exact pin; candidate kinds union across covered editions rejecting conflicts |
| `cli/src/bank_import.rs`, `import/src/lib.rs` | project each new entry with `accounting_date` selection; preparation hash binds ordered event-key/version pairs |
| `ledger/src/store/mod.rs` / `sqlite_fiscal.rs` | no schema migration; voucher rows keep pinned chart version |

### VAT, reports and close-period readers

| Place | Date or pin |
|---|---|
| `process/src/vat_reconciliation.rs` | exact-pin lookup or checked union of account kinds across vouchers' pinned editions, rejecting conflicts; roles/settlement resolve per sealed pin in domain |
| `ledger/src/reports.rs` | `fiscal_year_data` selection for year containing month-end; `row_for`, `traced_rows`, provenance policy and chart from selected chart; source evidence keeps original pins |
| `ledger/src/journal_export.rs` | account names/kinds from each original voucher pin; opening from presentation selection; no undated chart list |
| `process/src/close_period.rs` | selection and policy from `fiscal_year_data`/`chart_for_year`, including opening-not-yet-sealed fallback |
| `process/src/lib.rs` `snapshot_hash` | bind posting-date selection for the period being closed |
| `process/src/close_year.rs` | selection and policy from year; warnings, asset checks, previews, gates, breakdowns, archive, recomputation; adjustment accounts checked against both charts; previous-year comparison uses that year's own selection |
| `domain/src/statements*` | comparison input/recompute uses previous year's pinned selection; layout order resolves the selected policy; no undated lookup |

### CLI and documentation

| Place | Change |
|---|---|
| `cli/src/main.rs` `chart list` | `--at` uses posting-date selection; bare list works only for single edition, otherwise requires `--at`, reports selected version |
| `cli/src/main.rs` `init`, `cli/src/home.rs` | report base and schedule separately; upgrade remains additive |
| `docs/user/{fi,en}/...`, `CHANGELOG.md` | describe selector, dated chart list and upgrade reporting; update help |
| `crates/ledger/AGENTS.md`, generated reference README | ownership rule: per-year selection, base/schedule, frozen sidecar selection |

## Acceptance tests (delivery step 2)

- Hand-built scheduled homes: short/extended fiscal years, skipped labels,
  calendar redefinition, backdated seal.
- Bank statement spanning New Year A/B and overlapping replay atomically.
- Extend B boundary earlier into still-open prior year after January use.
- 8020, 8310, 8360, 8370, 8910 through report traces and journal export.
- Previous-year comparison across two editions uses the previous year's chart.
- Earlier-year bytes and package hashes unchanged after selection change;
  reverified; no latest-chart fallback.
- Broken selector, missing role, unexplained pin, older binary open/upgrade
  refusal (v2 file differs from base version).
