# Review — parallel reads inspection failure

- **Finder:** `gpt-6-astra` (call `76e8e5eed74848c6947a65b569239e7d`, attempt `f6da06ece2aa48b9a1feced6ad7c39b3`, role finder)
- **Mode:** focused `/llm-review`, local evidence checking by the host agent; no verifier called (routine, both findings settled locally)
- **Head reviewed:** `8c929ac1` (second issue work was outside this diff)
- **Generated:** 2026-12-28T19:20:00Z

## Findings

### F1 — An unchanged main file does not establish a consistent WAL snapshot

**Severity:** must-fix · **Confidence:** high
**Location:** `crates/ledger/src/store/read_only.rs:67–73,84–88`

- **Claim:** Checking only the main database stamp allows a WAL generation reset or overwrite under the copied WAL while the main file stays unchanged.
- **Evidence:** The initial fix compared only the main file stamp and copied the WAL without any stability check. A writer starting a new WAL generation after a checkpoint can overwrite the old WAL frames without changing the main file; a copied old prefix over the newer main database can describe a state that never existed.
- **Initial fix:** The follow-up checks that the copied WAL bytes remain a prefix of the current WAL (append-only growth is valid, reset or overwrite is `Changed`) and keeps the rollback-journal stamp check; a unit test pins growth versus overwrite. Fixed in `7f3ffe5f`.

### F2 — `Changed` bypasses schema refusal for commands without a subsequent ledger open

**Severity:** must-fix · **Confidence:** high
**Location:** `crates/cli/src/main.rs:1767`

- **Claim:** Returning `Ok(())` on `Changed` skips trial/store and migration guards for commands that do not open the ledger, such as `home upgrade`.
- **Evidence:** `check_initialized_store` returned early on `Changed`; `home upgrade` only calls `Ledger::upgrade_masterdata`, which never checks the fiscal schema. A concurrent writer moving the main file could let `home upgrade --apply` mutate an incompatible home.
- **Initial fix:** On `Changed`, the pre-open check now reads the schema through a live read-only connection (`probe_fiscal_schema_live`) and still runs `trial_store_guard` and `ensure_fiscal_store_current`; an idle old store remains refused before any live connection. Fixed in `7f3ffe5f`.

## Unresolved uncertainty

None. The WAL-reset interleaving was reasoned from the code and SQLite file format;
local reasoning confirmed it is reachable when a writer starts a new WAL generation
after a checkpoint, and the prefix check rejects it.

## Dropped candidates

None.

## Coverage

Reviewed the private-copy inspection, CLI pre-open schema check, doctor's shared
inspection, the new process test on ordinary and trial homes, and the upgrade and
migration opening paths. The host ran the focused ledger and CLI tests and the
parallel-process test; no authority service or real company home was used.
