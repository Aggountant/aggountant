# Result — randomized journal test repeatability

## What changed

- The randomized oracle in
  `crates/ledger/tests/it/voucher_journal.rs` now orders every model choice by
  a deterministic creation ordinal on `ModelEntry` instead of by the random
  voucher IDs. Source-document live selections, merge sibling pairs, process
  checks over attributed entries, and bank/model iteration no longer depend on
  hash-map or ID ordering.
- The sequence is one helper taking a seed and a step trace. A failure is
  caught locally (no process-wide panic hook) and re-raised with the seed in
  hex and every recorded step: operation, ordinal, number, key, bank reference
  and request id, never random voucher IDs. The trace also records the bank
  candidate count.
- The normal test runs two fixed seeds concurrently:
  `0x5eed_c0de` and `0x4dc6_afd7_005e_2448` (a sweep seed that exercised the
  process edit/replay path). It asserts at least one expected bank
  same-amount refusal runs. Its test time was 24.9 s in debug versus 31.0 s
  for the earlier single seed.
- An ignored test,
  `randomized_source_document_sequence_sweeps_many_seeds`, runs 300 seeds
  (the fixed seeds plus a deterministic LCG chain) in parallel and fails with
  the seed and steps of any failing run. It asserts that the sweep exercises
  expected bank same-amount refusals and reports their count.
- The bank oracle models the ledger's matching rule for a new entry against
  live source-document vouchers: same bank account, side, currency, numeric
  amount and a date within `DATE_TOLERANCE_DAYS`. A matching candidate must
  produce a refused batch (`written == false`, no results, one
  `BANK_ENTRY_POSSIBLY_BOOKED` conflict per live matching voucher, exact
  candidate IDs) and add no bank event. Half the new bank entries pick a live
  near-date source voucher's amount, so the refusal is exercised often rather
  than relying on a rare coincidence; the other half keeps ordinary import
  coverage.
- The process key replay operation now repeats the original request content
  from `journal_lookup_key().original`. After an edit, repeating the current
  live content under the same natural key is a different intent and is
  correctly refused with `IDEMPOTENCY_KEY_REUSE`; the original request is a
  replay that reports the current live entry.
- Removed a duplicate `verify_journal()` call from the bank check.

No ledger code changed. The sweep found no ledger defect to fix or file.

## How it was verified

- Normal test, debug:
  `cargo test -p aggountant-ledger --test it voucher_journal::randomized_source_document_sequence_checks_net_numbers_and_lineage`
  passed in 24.9 s test time (29.3 s process wall time), against 31.0 s for
  the same test before the change.
- Manual sweep, release:
  `cargo test --release -p aggountant-ledger --test it voucher_journal::randomized_source_document_sequence_sweeps_many_seeds -- --ignored`
  passed all 300 seeds in 234.7 s with 8 workers and exercised 1357 expected
  bank same-amount refusals.
- The first sweep (before the oracle changes) produced 114 failures out of
  300 seeds, all the same `IDEMPOTENCY_KEY_REUSE` refusal from the replay
  operation repeating edited current content instead of the original content.
  The ledger was right; the oracle was changed to repeat the original content.
  No other failure appeared, and no ledger issue was filed.
- Focused `/llm-review` with `gpt-6-astra`: finder call
  `a6acff70b14d4388958aa8e84a0e42a0` inspected the code without the diff and
  requested the exact diff; same-thread continuation call
  `a068578cb2a145ea95926ea778c6a5ff` reviewed the exact diff and returned no
  findings. Assessment beside the issue records no findings. Both calls were
  recorded under receipt `2026-12-28-llm-review-randomized-journal-test-repeatable`
  and verified as logged.
- Final gate: `scripts/ci-local.sh` passed on the tree (fmt, clippy
  `-D warnings`, cargo-deny, stable and Rust 1.89 build + full workspace tests,
  and the user-guide check including site build and practice month). No
  authority service or real company home was used.

## Decisions for later review

1. **Deterministic ordering uses a creation ordinal.** Each inserted model
   entry gets a fresh `ord` and choices sort by it. Alternatives: a synthetic
   slot label or key name. The ordinal is already implicit in the model's
   insertion sequence, needs no new naming scheme, and survives edits, splits,
   merges and undo because every fresh entry receives the next ordinal.
2. **Two fixed seeds run concurrently in the normal test.** The set is the
   original seed plus one sweep seed covering the edit/replay path; concurrency
   keeps wall time below the previous single-seed run. Alternative: run them
   sequentially (roughly doubling the test) or keep only one seed. The ignored
   300-seed sweep is the wide check by hand.
3. **Bank same-amount refusals are modelled and deliberately sampled.** Half
   the new bank entries use a live near-date source voucher's amount, so the
   expected refusal is exercised by the fixed seeds and hundreds of times in
   the sweep; the other half keeps ordinary import creation coverage.
   Alternative: leave uniform random amounts and hope a coincidence occurs,
   which would leave the refusal path nearly untested.
4. **Failure reporting catches panics locally.** `catch_unwind` around one
   seed run lets the test print the seed and trace without installing a
   process-wide panic hook, which crate rules forbid because tests share one
   process. The trace uses model ordinals, numbers, keys and bank references
   so it describes the seed's path without OS-random voucher IDs.
5. **Process replay repeats the original content.** `journal_lookup_key()`
   exposes both the original entry and current live entries; repeating the
   original request is the replay case, while current content after an edit is
   a different intent and must be refused. Alternative: have the replay
   operation repeat current content and expect refusal, which would stop
   exercising replay after edits.

## What was not done or is not covered

- No ledger, CLI, user-guide, `--help`, error-catalogue, bundled-skill or
  `CHANGELOG.md` change: this issue changes only the randomized test oracle.
- The ignored 300-seed sweep is not part of the normal gate; it is run by hand
  for wider coverage.
- No new issue was filed; no ledger defect was found.

## Failed or incomplete tool/review steps

The finder's first review call returned a context request because it could not
read the git diff; the same-thread continuation completed the review with the
exact diff attached and returned no findings. The model-performance record was
first rejected because its target was a path; the retry used the required
neutral slug and succeeded. No required step remained failed or incomplete.
