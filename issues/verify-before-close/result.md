# Result: verify-before-close

## What changed

- Month and year closes now start from one verified `BookSnapshot` of the
  sealed books, the same full chain verification `voucher verify` runs. A
  tampered chain refuses the preview or start with `HASH_CHAIN_BROKEN` before
  a run directory is created or anything is written.
- The verified snapshot feeds the close computation itself:
  - `close_period_content` reads the fiscal calendar, voucher bodies, opening
    balances, year data and period rows from that snapshot; close-period
    preview, start, gate view and approval use it. `start_close_period_seam`
    reuses the content it already built for the gate hash instead of rebuilding
    it in a second read, and `run answer approve` verifies before accepting a
    legacy gate.
  - `start_close_year` and `preview_close_year` take the year calendar,
    subperiods, blockers, adjustment period and close-year voucher keys from
    the same snapshot, and `close_year_blockers` uses `fiscal_year_data_in`
    over it. The plan is no longer built from several separate snapshot reads.
- Added `BookSnapshot::year_vouchers` (made public),
  `BookSnapshot::year_close_periods` and
  `BookSnapshot::close_year_voucher_keys`, with the shared close-coverage
  helper moved into `snapshot.rs`; `Ledger::year_close_periods` keeps its
  non-decoding fast path through the same helper.
- Tests:
  - `verified_snapshot::close_previews_and_starts_verify_once_whatever_the_ledger_size`
    asserts close-period and close-year previews and starts perform one chain
    verification and one snapshot read and decode each voucher once for 5 and
    25 vouchers.
  - `verified_snapshot::tampered_voucher_in_an_earlier_period_stops_both_closes_before_a_run_is_created`
    tampers an earlier-period voucher and asserts both closes return
    `HASH_CHAIN_BROKEN` with no run created.
  - `sqlite_fiscal::migration_tests::every_opening_path_refuses_an_old_or_new_store_with_the_same_error`
    enumerates `SqliteFiscalStore::open`, `SqliteFiscalStore::open_read_only`,
    `Ledger::open` and `Ledger::voucher_proposal_context`, and shows each
    refusing an older store (`STORE_MIGRATION_REQUIRED`) and a newer store
    (`STORE_ERROR`) with the same named error and leaving the version unchanged.
- User guide (`close-month.md`, `year-end.md` in Finnish and English) now says
  close previews/starts verify the voucher chain and stop with
  `HASH_CHAIN_BROKEN`; `CHANGELOG.md` records the change.

## How it was verified

- `scripts/ci-local.sh` passed on the final rebased tree: fmt, Clippy with
  `-D warnings`, cargo-deny, stable and Rust 1.89.0 builds and full workspace
  tests, and the user-guide check (41 page pairs, site build, practice month).
- Focused tests run separately: `aggountant-process` close_period/close_year/
  verified_snapshot integration tests, `aggountant-ledger` full integration and
  migration unit tests including the new opening-path enumeration, and the new
  close operation-count tests.
- Review: focused `/llm-review` with `gpt-6-astra` on the final diff
  `9e90141..7ef7db9`. The finder's first call (`264677dfca72451fb82165af586b88d6`)
  inspected the files but could not run Git and made a context request; the
  same thread reviewed the attached diff in call
  `d465bdedfd4f40ed95ef46218f6dab9c` and returned no findings. Both calls are
  recorded in the model-performance corpus as
  `2026-12-28-llm-review-verify-before-close` (receipt verified for both IDs).
  `/assess-findings` found no rows; `review.md`, `assessment.md` and
  `assessment.json` are beside this issue.
- `explicit-store-migration` had landed on the source branch before the final
  rebase; its shared `refuse_unless_openable` / `STORE_MIGRATION_REQUIRED`
  implementation already covered all four opening paths, so this slice added
  only the enumerating test and found nothing missing.
- No authority service or real company home was contacted; all fixtures are
  synthetic.

## What was not done or is not covered

- No cache was added on `Ledger` or `ProcessEngine`; every close command reads
  its own verified snapshot.
- No store schema or format change and no new error code. The store-migration
  guide and `STORE_MIGRATION_REQUIRED` documentation came from
  `explicit-store-migration`, already on the source branch.
- The close-year start still reads the fixed-asset register and fiscal-year
  row through their existing single-row Ledger readers outside `BookSnapshot`;
  those are not voucher-chain or close-plan reads and were left as they were
  to keep `close_year.rs` changes small.
- No timings were measured for close commands; the operation-count tests
  assert one verification and one snapshot read independent of ledger size.

## Decisions for later review

1. **Verify previews and gate views as well as starts.**
   Choice: make `close_period_content` read a verified snapshot so preview,
   start, `run show` gate view and approval all refuse a broken chain; close
   answer approval also verifies before accepting a legacy gate.
   Alternatives: verify only in `start_close_period_seam` and
   `start_close_year`.
   Reason: a preview or approval computed from a tampered store would show or
   bind figures from books whose chain does not verify. The verified read is
   shared by the computation, not added as an extra check.
2. **Reuse the start's close content for the gate hash.**
   Choice: `start_close_period_seam` builds content once from the verified
   snapshot before the Open→Closing transition and passes it to
   `open_close_gate_with_content`, which hashes it with a fresh period view.
   Alternatives: rebuild the content in `open_close_gate`, which would read
   and verify again in the same command.
   Reason: content depends on vouchers, fiscal data, chart and obligations, not
   on the period's Open→Closing state; the gate hash still reads the current
   period row under the accepted transition.
3. **Expose snapshot close helpers on `BookSnapshot`.**
   Choice: add public `year_vouchers`, `year_close_periods` and
   `close_year_voucher_keys` to `BookSnapshot` and keep `Ledger`'s existing
   methods.
   Alternatives: add another set of `*_in` methods on `Ledger` or read raw
   snapshots inside close-year helpers.
   Reason: `BookSnapshot` is already the verified value passed between process
   helpers; pure reads over it keep one read per command and reuse the local
   checked lookup already used for close-year keys.
4. **No separate store-opening fix when the migration branch landed.**
   Choice: keep only the enumerating test; the landed explicit-migration branch
   already enforces the version check in all four opening paths.
   Alternatives: duplicate the check in this slice.
   Reason: the single shared `refuse_unless_openable` / `require_current` path
   gives the same named error, and the test proves all four paths refuse old and
   new stores.
5. **Guide wording for close verification.**
   Choice: state in the close-month and year-end task pages that verification
   runs at preview and start and stops with `HASH_CHAIN_BROKEN`, without
   duplicating the troubleshooting facts.
   Alternatives: only update the CHANGELOG.
   Reason: the guide describes what happens when a close starts; a tampered
   chain is now a refusal there rather than something the agent only checks by
   hand.

## Acceptance criteria

- [x] A tampered voucher in an earlier period stops both closes before a run is
  created.
- [x] A test enumerates the opening paths and shows each one refusing a store
  that is too old or too new.
