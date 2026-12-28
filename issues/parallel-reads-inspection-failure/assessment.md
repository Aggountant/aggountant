# Assessment — parallel reads inspection failure

- **Source review:** `issues/parallel-reads-inspection-failure/review.md`
- **Head assessed:** `8c929ac1`; findings fixed in `7f3ffe5f`.
- **Generated:** 2026-12-28T19:40:00Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Unchanged main file does not establish a consistent WAL snapshot | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX |
| F2 | Changed bypasses schema refusal for commands without a subsequent ledger open | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX |

FIX: 2   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: Confirmed; check that copied WAL bytes remain a prefix of the current WAL (growth valid, reset/overwrite refused) and keep journal stamp stability, with a unit test.
- F2: Confirmed; on Changed read the schema through a live read-only connection so schema and trial guards still run for commands that do not open the ledger.
