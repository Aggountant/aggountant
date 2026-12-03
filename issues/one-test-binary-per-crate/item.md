---
created: 2026-12-03
updated: 2026-12-03
type: chore
status: open
priority: normal
lane: test-layout
lane_seq: 10
collision: [crates/cli/tests, crates/ledger/tests, crates/process/tests, crates/broker/tests, crates/import/tests, crates/wire/tests, crates/domain/tests, crates/model/tests, crates/vero-vat-api-mock/tests]
---

# Build each crate's integration tests as one test binary

_Source: crates/*/tests_

## Description

Cargo builds and links every file directly under crates/*/tests/ as its own test binary with full debuginfo (85 files: cli 33, ledger 17, process 15, broker 8, import 3, wire 3, domain 2, model 2, vero-vat-api-mock 2). On a warm CI cache the test step spends about 40 s compiling and linking against about 23 s running tests, and every local cargo test pays the same link cost. Merge each crate's integration tests into one target (tests/it/main.rs declaring each former file as a module) so each crate links one test binary. The same tests must run with the same assertions, none newly ignored, and tests that relied on process isolation must stay isolated.
