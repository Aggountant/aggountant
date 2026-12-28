# Focused review: verified book snapshot

- Scope: the diff `b3fcf21..2a5a450` of issue
  `issues/verified-book-snapshot` (verified snapshot type, report, journal
  export, VAT preview and close-year statement reads, operation-count tests,
  and one clippy-only range-pattern edit in `crates/model/src/newtype.rs`).
- Method: `/llm-review`, routine rigor; production bookkeeping read paths, data
  integrity. Finder: `gpt-6-astra` (one call,
  `07fc72cd5ecc4e9c8072a3a98e9148b7`). Verifier not called: the single finding
  was confirmed locally, fixed in `92eccb0`, and covered by focused regression
  tests; no material uncertainty remained.
- Reviewed snapshot: `2a5a450`; fix verified at `92eccb0`.

## F1 — Must fix: raw-snapshot consumers bypass existing voucher integrity checks

- Location: `crates/ledger/src/snapshot.rs` (`BookSnapshot` accessors),
  `crates/process/src/file_vat/status.rs` (`voucher_sources` / unfiled
  corrections) and `crates/process/src/close_year.rs`
  (`attributed_natural_keys`).
- Claim: the changed paths previously went through `Ledger::voucher(number)`,
  whose `decode_view` rejects a stored hash that does not bind the row's
  `prev_hash` and canonical bytes, and a body whose number or chart version
  disagrees with its row, with `VOUCHER_READ_CORRUPT`. The first version used
  `Ledger::snapshot`, which only strict-decodes canonical bytes, then read
  source fingerprints and natural keys unchecked. It also used `filter_map` for
  attributed vouchers, which would silently drop a missing target that
  `voucher(number)` had refused with `VOUCHER_NOT_FOUND`.
- Local evidence: confirmed by reading the diff and the old `voucher()` /
  `decode_view` path. With a filed VAT Run, mutating a voucher's `prev_hash`
  while keeping canonical bytes and stored `hash` would let the raw snapshot
  fingerprint path succeed instead of refusing `VOUCHER_READ_CORRUPT`; the same
  applied to close-year attributed voucher keys.
- Impact: a corrupt store could make VAT status or close-year plan checks
  accept a voucher's fingerprint or leave an attributed voucher out instead of
  refusing at the existing point and code.
- Fix applied in `92eccb0`: `BookSnapshot::voucher` and `voucher_source` run the
  same local record checks as `decode_view` without re-decoding and return the
  existing `VOUCHER_READ_CORRUPT` / `VOUCHER_NOT_FOUND` errors.
  `Ledger::close_year_voucher_keys` reads attributed and unattributed keys from
  one snapshot, checks each attributed voucher through `decode_view`, and is
  used by the close-year plan and attribution checks. Regression tests:
  `verified_snapshot::close_year_keys_refuse_a_corrupt_attributed_voucher` and
  `file_vat_status::status_refuses_a_corrupt_vat_voucher_instead_of_using_its_fingerprint`.
- Confidence: high. Severity: must-fix (data integrity refusal weakened).

## Dropped candidates

None.

## Coverage

Read: the full diff, `crates/ledger/src/{lib,reports,journal_export,snapshot}.rs`,
the process file-vat and close-year call sites, and all changed tests. Tested:
focused ledger and process snapshot tests, full ledger and process integration
suites, and `cargo clippy --workspace --all-targets -- -D warnings`. Outside
scope: no reviewer call checked the before/after timing numbers (the host
measured them before and after on the same debug build) or future concurrent
writer behavior beyond SQLite's snapshot transaction, which was unchanged.
