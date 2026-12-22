# Focused review: doctor SQLite snapshots

Finder: `gpt-6-astra`, call `e0f7f15cb35446ddab3037b017c73200`.
Snapshot: pre-fix store-reading diff against `fc778fc`, including the diagnostic
CLI regressions. Scope: a false OK or a company-home write during inspection
of an idle store. The reviewer did not build or run the tests. This was the
requested focused review; no independent verifier was run. The fixes were
checked against the fiscal read-only guard, SQLite's documented file format,
actual SQLite recovery, and a syscall trace. Model assessment receipt
`2026-12-22-llm-review-doctor-sqlite-snapshot` was verified.

## F1: A writable copy is rejected by the fiscal inspector

Should fix, high confidence. In `doctor::database` the initial implementation
passed a writable connection to `FiscalInspection::from_connection`, which
rejects it (`crates/ledger/src/lib.rs`). The initial hot-rollback regression
exposed this rejection. The final code uses a writable handle only to trigger
rollback recovery on the private copy and then closes it. All inspectors get a
read-only handle, including the WAL case. Regressions now pass a hot rollback
journal through successful fiscal chain verification and check that a committed
WAL-only chain change actually reaches that verifier.

## F2: SQLite can ignore a damaged WAL header and return an older state

Must fix, high confidence. `doctor::check_schema` can see `journal_mode=wal`
and `quick_check=ok` even when SQLite ignores a damaged WAL header. A local
SQLite experiment flipped one header checksum bit: the intact WAL yielded the
new schema, while the damaged WAL yielded the old schema and still passed
`quick_check`. Doctor now verifies the header in the copied WAL and warns
instead of opening an unrecognizable snapshot. The regression keeps both files
unchanged and checks that the chain verdict is withheld. SQLite still decides
which frames belong to complete transactions; checking the header is not a
promise to detect all missing or damaged WAL frames.

## Assessment

| Finding | Confirmation | Likelihood | Readability | Architecture | Decision |
|---|---|---|---|---|---|
| F1 | Confirmed | Every fiscal snapshot needing side files | Clearer recovery/inspection boundary | Minor; no ledger API changes | Fix now |
| F2 | Confirmed | Occasional after an interrupted write, damaged storage, or a partial restore | Explicit scope of checks | None; shared by the three stores | Fix now |

No findings were dropped or left open. One diagnostic opener handles all three
stores and borrows SQLite's recovery logic rather than emulating recovery.
The header check exists because SQLite can silently fall back; it does not
parse frames. The patch adds no store write path, cross-database recovery,
background capture, or custom VFS.
