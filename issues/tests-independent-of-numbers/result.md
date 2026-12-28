# Result — tests-independent-of-numbers

## What changed

- Added a test-only voucher-number offset in the ledger. A debug build reads
  `AGGOUNTANT_TEST_VOUCHER_NUMBER_OFFSET` and seeds a fresh fiscal store's
  counter and chain head with that offset. A release build compiles
  `test_number_offset()` as the constant `0` and has no code path that reads
  the variable.
- Verification accepts the normal base `1`, and in a debug build with the
  offset variable set also the offset base, so old fixture stores still verify
  during an offset run. Release verification accepts only base `1`.
- Updated ledger, CLI and process tests to take later voucher numbers from the
  response that created the voucher (seal result, verify head, or another
  response) instead of writing down `1`, `2`, `3`, ... in later calls, SQL
  updates and assertions.

No user guide, `--help`, error catalogue, bundled skill or `CHANGELOG.md`
changed: there is no user-facing behaviour change.

## How verified

`scripts/ci-local.sh` passed on the rebased final tree: fmt, clippy,
cargo-deny, stable and MSRV build plus test, and the user-guide check.

The offset run (not added to hosted CI, per the brief):

```sh
AGGOUNTANT_TEST_VOUCHER_NUMBER_OFFSET=1000 \
CARGO_TARGET_DIR=history/target \
CARGO_BUILD_JOBS=4 \
cargo test --workspace --locked --no-fail-fast
```

All tests pass under the offset except these independent number/stored-byte
expectations, kept intentionally:

1. `aggountant-ledger` unit `store::sqlite_fiscal::migration_tests::fresh_fiscal_store_is_stamped_and_seeded` — a fresh series starts at voucher #1 (`next_number == 1`, `head_num == 0`).
2. `aggountant-ledger` integration `seal::seal_then_verify_light_path` — the first two vouchers of a series are #1 and #2 and the head is #2.
3. `aggountant-ledger` integration `seal::concurrent_seal_is_atomic_gapless_and_chained` — concurrent creation produces exactly `1..=total` with no gaps.
4. `aggountant-ledger` integration `close_package::a_golden_close_package_hash_is_pinned` — pinned hash over the sealed voucher and statement bytes.
5. `aggountant` CLI integration `journal_export::journal_matches_the_golden_file` — pinned journal bytes containing the stored voucher numbers.
6. `aggountant-process` integration `structured_receipt::single_amount_receipts_keep_fingerprint_preparation_hash_and_sealed_bytes` — pinned sealed bytes and hash of the old vouchers.

Every other test in the workspace passed in the offset run.

## Assertions

No assertion was removed. Assertions that pinned a non-subject voucher number
now compare against the number returned by the creating response; assertions
whose only purpose was to prove a voucher exists check the returned positive
number or look the voucher up by it; tests that tamper with a stored row now
address that row by its response number.

## Decisions for later review

- **Offset hook location and gating.** Choice: a `#[cfg(debug_assertions)]`
  environment hook in the ledger, seed-only on a fresh store, with release
  compiling a constant `0` and no environment read. Alternatives: a Cargo
  feature (rejected because it can be enabled in a release build), or a
  separate test binary/wrapper (rejected as much more machinery for the same
  evidence). Reason: release builds cannot switch the offset on, and normal
  debug runs with no variable set are unaffected.
- **Verification during an offset run.** Choice: debug verification accepts
  the normal base `1` as well as `1 + offset` when the offset is set. Alternative:
  accept only the offset base while the variable is set. Reason: tests that
  open the checked-in fixture home use an un-offset old store and must still
  verify; release verification remains strict on base `1`.
- **`doctor_cli` subprocess environment.** Choice: its `env_clear()` test helper
  re-adds `AGGOUNTANT_TEST_VOUCHER_NUMBER_OFFSET` when present. Alternative:
  loosen debug verification to accept any contiguous base without the variable
  (rejected as a wider debug-only weakening). Reason: the helper deliberately
  clears the environment, and the offset store it opens must verify under the
  same test configuration.
- **Model review.** Skipped, following the task brief: "No model review is
  needed for this mechanical change; the evidence is the suite passing both
  with and without the offset." The gate and the offset run are the evidence;
  no review or assessment files were written.

## What was not done

- The offset run is not part of hosted CI, as instructed.
- The six independent expectations above still fail under the offset because
  their subject is the number or pinned stored bytes; they were deliberately
  not rewritten to follow the offset.
