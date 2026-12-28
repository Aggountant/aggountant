# Plan — Read one verified snapshot of the books per computation

## Read paths that verify or decode vouchers today

Counted per call of the public operation. "Snapshot read" is one
`SqliteFiscalStore::verification_snapshot` call (all voucher rows read in one
transaction); "verify" is one full chain walk (`Ledger::verify_snapshot`);
"decode" is one strict decode of canonical voucher bytes.

### `crates/ledger/src/lib.rs`

- `Ledger::verify` / `FiscalInspection::verify`: 1 snapshot read, 1 chain
  verify, decodes every voucher once.
- `period_vouchers`: 1 snapshot read, decodes every voucher once, filters by
  posting date after decoding.
- `vat_period_vouchers`: 1 snapshot read, decodes every voucher once, filters
  by `in_vat_period` after decoding.
- `vat_corrections_sealed_after`: 1 snapshot read, decodes every voucher once.
- `voucher(number)`: 1 snapshot read of all voucher rows, then one local
  `decode_view` (no chain verify).
- `list_vouchers`: 1 snapshot read, decodes every voucher through
  `decode_view`.
- `fiscal_year_data`: 1 snapshot read, decodes every voucher once.
- `year_vouchers`: 1 snapshot read, decodes every voucher once.
- `vouchers_attaching`: 1 snapshot read, decodes every voucher through
  `decode_view`.
- `adjustment_attribution` / `adjustment_attributions_for_year`: 1 snapshot
  read, no voucher decode.
- `unattributed_vouchers_with_key_prefix`: 1 snapshot read, no voucher decode.
- `acquire_filing_authority` / `year_close_periods`: 1 snapshot read of
  period rows, no voucher decode.
- `attribute_adjustment`: single-row `read_voucher(number)` and one decode
  (write path precondition).
- Single-voucher natural-key reads (`sealed_number`, seal replay/check):
  single-row `read_voucher_by_natural_key`, no whole-ledger read or decode.

### `crates/ledger/src/reports.rs`

- `monthly_statements_report`: `verify` (1 snapshot read + chain verify +
  decode all), a calendar read, `fiscal_year_data` (1 snapshot read + decode
  all), one `voucher(number)` per year-to-date voucher (1 full snapshot read
  each, so O(n²) row reads), and one `period_view` row read.

### `crates/ledger/src/journal_export.rs`

- `export_journal`: `verify` (1 snapshot read + chain verify + decode all), a
  calendar read, `fiscal_year_data` (1 snapshot read + decode all), and one
  more `verification_snapshot` to read the sealed identities of the vouchers
  in range (decode the wanted rows again).

### `crates/process/src/file_vat.rs`

- `derive_verified_filing`: `verify` (1 snapshot read + chain verify + decode
  all), `vat_period_vouchers` (1 snapshot read + decode all), then
  `voucher_sources` calls `voucher(number)` once per VAT voucher (1 full
  snapshot read each, so O(n²) row reads).
- `preview_offline_vat`: the above, plus `period_view` row, `vat_filings`,
  `unfiled_vat_corrections` (`vat_period_vouchers` snapshot + per-voucher
  `voucher(number)` reads, or `vat_corrections_sealed_after` snapshot + decode
  all), and `period_vouchers` (snapshot + decode all) for the
  `VAT_CORRECTIONS_OF_OTHER_PERIODS` attention item. Figures and attention
  items therefore come from different snapshots.
- `assert_current_filing_proposal` (submission guard after approval) calls
  `derive_verified_sealed_filing` fresh; that separate read is the safety check
  and is kept.

### `crates/process/src/close_year.rs`

- `compute_year_statements` and `build_tase_erittelyt`: each calls
  `fiscal_year_data` (1 snapshot read + decode all) and the chart.
- `attributed_natural_keys`: `adjustment_attributions_for_year` (1 snapshot
  read) then `voucher(number)` once per attributed voucher (1 full snapshot
  read each, O(n²)).
- `assert_no_unplanned_close_year_vouchers`: `attributed_natural_keys` plus
  `unattributed_vouchers_with_key_prefix` (1 snapshot read).
- `close_year_blockers`: `period_view` rows and `fiscal_year_data` (1 snapshot
  read + decode all) to test the previous year's seal precondition.

## Design

Add one small `BookSnapshot` value in `aggountant-ledger`: one consistent
snapshot of vouchers, chain head, calendar, periods, fiscal years and
attributions, with every voucher body decoded once. `Ledger::verified_snapshot`
additionally runs the existing full chain verification once and reuses the
bodies that verification decoded, so a computation takes all voucher reads,
head data, period state and VAT filings from that value. A raw
`Ledger::snapshot` keeps the non-verifying read paths' current refusal behavior
(no new full-chain refusals where the read did not check the chain before).

- `monthly_statements_report`, `export_journal`, VAT preview/start/submission
  derivation and close-year statement computation call `verified_snapshot`
  once and pass the snapshot to every voucher lookup, period lookup and filing
  list they need.
- `Ledger::voucher(number)` reads the single voucher row instead of loading
  the whole ledger's rows.
- `unfiled_vat_corrections` and the preview's attention items read from the
  same verified snapshot as the figures. No snapshot is cached on `Ledger` or
  the process engine, so the fresh read after an approval remains a separate
  snapshot.
- Close-year attribution/plan checks take their attributed and unattributed
  vouchers from one snapshot instead of one full read per attributed voucher.
- No store schema or format changes; `store/migrations.rs` and
  `SqliteFiscalStore::open` are left alone.

## Verification

- Thread-local read counters in the ledger count snapshot reads, full chain
  verifications and voucher decodes; tests assert report, export and VAT
  preview use one snapshot and one verification regardless of ledger size, and
  that a single-voucher read decodes only that voucher with no snapshot read.
- Tampered-voucher tests cover each changed read path.
- Before/after timings for 1 000 and 4 000 synthetic vouchers are recorded in
  `result.md`.
