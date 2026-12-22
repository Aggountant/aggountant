---
created: 2026-12-03
updated: 2026-12-22
type: chore
status: done
priority: normal
lane: test-layout
lane_seq: 10
collision: [crates/cli/tests, crates/ledger/tests, crates/process/tests, crates/broker/tests, crates/import/tests, crates/wire/tests, crates/domain/tests, crates/model/tests, crates/vero-vat-api-mock/tests]
closed: 2026-12-22
---

# Build each crate's integration tests as one test binary

_Source: crates/*/tests_

## Description

Cargo builds and links every file directly under crates/*/tests/ as its own test binary with full debuginfo (85 files: cli 33, ledger 17, process 15, broker 8, import 3, wire 3, domain 2, model 2, vero-vat-api-mock 2). On a warm CI cache the test step spends about 40 s compiling and linking against about 23 s running tests, and every local cargo test pays the same link cost. Merge each crate's integration tests into one target (tests/it/main.rs declaring each former file as a module) so each crate links one test binary. The same tests must run with the same assertions, none newly ignored, and tests that relied on process isolation must stay isolated.

## File mapping

Every `crates/<crate>/tests/<name>.rs` moved to
`crates/<crate>/tests/it/<name>.rs` and is declared as `mod <name>;` in
`crates/<crate>/tests/it/main.rs`, so a test's name is unchanged
(`<name>::<test>`) and runs as `cargo test -p <package> --test it <name>::`
instead of `--test <name>`. `crates/cli/tests/common/mod.rs` became
`crates/cli/tests/it/common/mod.rs`. Fixtures (`tests/fixtures/`,
`tests/golden/`) did not move.

Two files stay their own binary, under their old path and `--test` name:

- `crates/cli/tests/layering.rs` (`--test layering`), the layering test that
  CI and `crates/AGENTS.md` name;
- `crates/wire/tests/golden.rs` (`--test golden`), the JCS golden-fixture
  test that CI names and `--features regen-goldens` regenerates.

Collision tokens re-mapped in the same change:
`@vat-per-direction-check-test` now names `crates/process/tests/it/file_vat.rs`.
A token naming a crate's tests directory (`crates/cli/tests` in
`@skill-cli-contract-tests`) still covers the moved files.

## Resolution

### 2026-12-22T10:37:16Z · @issuectl

Every crate's integration tests build as one binary on main (da97935 to 288ac60); layering.rs and golden.rs stay separate as planned.
