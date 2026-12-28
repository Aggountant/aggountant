# Result: verified book snapshot

## What changed

- Added `BookSnapshot` in `crates/ledger/src/snapshot.rs`: one consistent read
  of the vouchers, chain head, calendar, periods, fiscal years and
  attributions, with each voucher body decoded once. `Ledger::verified_snapshot`
  also runs the existing full chain verification and reuses the bodies that
  verification decoded; `Ledger::snapshot` keeps the existing non-verifying
  read behavior for paths that did not check the chain before.
- Reports (`monthly_statements_report`), journal export (`export_journal`),
  VAT preview (`preview_offline_vat`), VAT filing derivation and close-year
  statement computation (`compute_year_statements`, `build_tase_erittelyt`) now
  read one verified snapshot and take every voucher identity, body, period
  state and filing list from it.
- VAT preview figures, filings and all attention items (including untimed
  corrections and corrections of other periods) come from the same snapshot.
  No snapshot is cached on `Ledger` or the process engine, so the fresh read
  after a filing approval in `assert_current_filing_proposal` remains a
  separate safety check.
- `Ledger::voucher(number)` now reads one voucher row instead of loading the
  whole ledger; natural-key reads already did. Close-year plan/attribution
  checks use one snapshot for attributed and unattributed keys instead of one
  full ledger read per attributed voucher, while keeping the local
  `VOUCHER_READ_CORRUPT` / `VOUCHER_NOT_FOUND` checks formerly made through
  `voucher(number)`.
- Added hidden thread-local read-operation counters for tests. No store schema
  or format changed, and no output bytes changed.

## How it was verified

- Operation-count tests assert report, export and VAT preview each perform
  **1 full chain verification and 1 snapshot read**, independent of ledger size
  (5 vs 25 synthetic vouchers), and decode each voucher once. They also assert
  a single-voucher by-number read decodes only that voucher with no snapshot
  read, and a natural-key lookup does no snapshot read.
- Tampered-voucher tests cover every changed read path:
  `monthly_reports::report_refuses_a_locally_consistent_but_broken_voucher_chain`
  (existing), `verified_snapshot::export_and_year_snapshot_refuse_a_tampered_voucher`,
  `verified_snapshot::vat_preview_refuses_a_tampered_voucher_chain`,
  `close_year::statements_computation_refuses_a_tampered_voucher_chain`,
  `verified_snapshot::close_year_keys_refuse_a_corrupt_attributed_voucher`,
  `file_vat_status::status_refuses_a_corrupt_vat_voucher_instead_of_using_its_fingerprint`,
  and the existing `voucher_read::corrupt_or_missing_canonical_fields_fail_as_source_invariants`.
- Existing tests pass without changed expectations (`aggountant-ledger`: 178,
  `aggountant-process`: 292 in the changed crates' integration suites).
- `scripts/ci-local.sh` passed on the final tree: fmt, clippy, cargo-deny,
  stable and MSRV build plus full workspace tests, and the user-guide check
  (site build and practice month).
- Review: focused `/llm-review` with `gpt-6-astra` (call
  `07fc72cd5ecc4e9c8072a3a98e9148b7`, recorded in the model-performance corpus
  as `2026-12-28-llm-review-verified-book-snapshot`), then `/assess-findings`;
  both are in `review.md` and `assessment.md`/`assessment.json` beside this issue. The one
  confirmed finding was fixed in `92eccb0` before landing.

### Before and after timings

Synthetic Esimerkki-style ledger, same debug build profile and same homes,
one voucher per seal with two postings, 2026-01; milliseconds measured around
each computation. Baseline was one run per size; after is the median of three
runs after the review fix.

| Vouchers | Computation | Before | After |
| --- | --- | --- | --- |
| 1 000 | `monthly_statements_report` | 4 013 ms | 127 ms |
| 1 000 | `export_journal` | 179 ms | 87 ms |
| 1 000 | `preview_offline_vat` | 3 842 ms | 91 ms |
| 4 000 | `monthly_statements_report` | 73 169 ms | 558 ms |
| 4 000 | `export_journal` | 755 ms | 367 ms |
| 4 000 | `preview_offline_vat` | 78 451 ms | 390 ms |

## What was not done / not covered

- No user-guide, `--help`, error-catalogue, skill or `CHANGELOG.md` update:
  command surfaces, error codes and output bytes are unchanged.
- No store schema/version change; `store/migrations.rs` and
  `SqliteFiscalStore::open` were left untouched.
- The review was routine one-model finder only; no verifier call was needed.
  Timings were not independently checked by the reviewer.
- `crates/model/src/newtype.rs` got a one-line clippy range-pattern fix
  (`b'A' | … | b'F'` → `b'A'..=b'F'`) because stable Rust 1.101 made the gate
  fail on untouched code; behavior is identical.

## Decisions for later review

1. **Explicit snapshot parameter rather than a cache.**
   Choice: compute a `BookSnapshot` per computation and pass it to the read
   helpers; no cache on `Ledger`.
   Alternatives: memoize the verified snapshot on `Ledger` or in the process
   engine.
   Reason: a cache would hide staleness and would risk sharing a snapshot
   between an approval and the submission safety read; the brief preferred a
   small snapshot type over a cache.
2. **Separate verified and raw snapshot constructors.**
   Choice: `verified_snapshot()` for report/export/VAT preview/close-year
   statements; `snapshot()` for read paths that did not verify the whole chain
   before, with checked accessors reproducing the old `voucher()` local
   `decode_view` refusals.
   Alternatives: make every snapshot verify the whole chain, or keep the old
   per-call queries.
   Reason: preserving the exact refusal points and error codes avoids
   weakening or silently moving a tamper refusal, and keeps full pre-close
   verification in issue `verify-before-close`.
3. **Close-year statement verification.**
   Choice: `compute_year_statements` and `build_tase_erittelyt` use
   `verified_snapshot`, while close-year plan/attribution key checks use the
   raw snapshot with local per-voucher checks.
   Alternatives: verify in every close-year helper.
   Reason: statement figures are the computation named in the issue; plan
   checks keep their old local checks and one-read performance. Full
   verification before the whole close starts belongs to `verify-before-close`.
4. **Public snapshot and hidden operation counters.**
   Choice: expose `BookSnapshot`, `Ledger::snapshot`, `Ledger::verified_snapshot`,
   `Ledger::fiscal_year_data_in` and `Ledger::close_year_voucher_keys`; keep the
   thread-local counters behind `#[doc(hidden)]` test helpers always compiled.
   Alternatives: keep everything crate-private or gate counters behind a
   feature.
   Reason: process crate computations need the shared snapshot, and the
   acceptance test counts operations across both crates using the normal test
   build without extra features.
5. **Single-voucher lookup by number.**
   Choice: use the existing single-row `read_voucher(number)` plus
   `decode_view`; natural key already used a single-row lookup.
   Alternatives: keep loading `verification_snapshot` and finding the row.
   Reason: avoids reading the whole ledger for one voucher without changing
   the local error codes.
