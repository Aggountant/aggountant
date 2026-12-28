# Result — trial voucher readability

## What changed

- **Text output (`crates/cli/src/voucher_change.rs`, `crates/cli/src/main.rs`):**
  trial `voucher show`, `voucher change --dry-run`/apply, `voucher history`,
  `voucher changes [SEQ]` and `voucher numbers` speak by voucher number and
  state words (`live`, `retired`, `reversal of #N`), with no `v1`, raw IDs,
  content/changeset hashes or changeset kinds such as `voucher_change`. Exact
  versions, IDs and hashes remain in `--json`. `voucher seal` text no longer
  appends the hash.
- **History, changes and content diff:** `voucher history` and `voucher changes`
  show Finnish local time (`domain::bank_days::finnish_local_time`) to the
  second and a content diff of account, amount, VAT treatment and document/
  posting dates. History now carries the full changeset transitions for each
  changeset touching the selected slot, so a split reads `split #4 into #4, #7`
  and a merge reads `merged #4, #7 into #4`; multi-entry content blocks label
  both dates when they differ.
- **Number register and verify:** `voucher numbers` shows only each number's
  present state and present retirement reason (an undone retirement disappears
  when the number returns live); `voucher verify` reports live vouchers and
  chain entries separately in text and adds `live_voucher_count` in JSON.
- **Journal views:** `JournalEntryState` carries the stored body (for the
  content diff), reversal info carries `target_number`, and history events
  carry `changeset_kind`; CLI history adds `changesets` and account names for
  rendering. These are read-only additive JSON fields; the journal schema and
  stored bytes are unchanged, so a trial home made by the previous build still
  opens.
- **Practice script and docs:** `docs/user/practice/run-trial-practice-month.sh`
  prints each case heading, command and output while keeping every figure and
  output check. Both guide languages, `docs/user/practice/README.md`, the
  bundled `change-voucher` skill and `CHANGELOG.md` describe the readable output
  and the one-document merge limit.

## Decisions for later review

- **Different documents are not merged in the first version.** An invoice and
  its credit note are two accounting documents: merging them would erase the
  credit note's own document, evidence and history behind the invoice. Two
  receipts of one purchase are likewise two source documents; a duplicate is
  voided or corrected in its own document, and several lines or receipts of
  one purchase are captured as one voucher with lines rather than merged after
  the fact. A document is the permanent unit of evidence and history, so merge
  stays limited to live parts of one document (split parts, an edited
  replacement). The refusal remains `VOUCHER_STATE_CONFLICT` and the guide states
  the limit.
- **Finnish local time in text.** The hand-written EU rule in
  `domain::bank_days` already formats Finnish local time for dates and notes;
  using it for history/changes avoids bundling tz data and keeps stored JSON
  times unchanged.
- **JSON additions, no storage change.** Content bodies, reversal target
  numbers, event changeset kind and full history changesets are additions to
  read views; no journal table, schema version or canonical bytes changed.
- **Approval hash stays in `--json`.** `change_hash` no longer appears in text
  output; the agent reads it from `--json` as the guide says. The stale-base
  error still names the current snapshot's id/version/hash for diagnosis; the
  human output of the read/change commands stays clean.
- **One reason per present retirement.** The number register walks the
  number's events and keeps only the latest retirement not followed by a
  return to live, so a number that returned through an undo shows its present
  state, and a later re-retirement shows only its present reason.

## How it was verified

- Focused CLI tests `trial_voucher_commands::` (including the new
  `trial_text_output_speaks_numbers_states_local_time_and_content`, which checks
  words/numbers, local time, content/amount/dates, undo-returned numbers,
  verify counts, split history and different-document merge refusal) passed.
- `docs/user/practice/run-trial-practice-month.sh` passed and its 385-line
  transcript was inspected for forbidden version/ID/kind text.
- `scripts/check-user-guide.sh` passed: 42 page pairs, site build and both
  practice scripts.
- Full `scripts/ci-local.sh` passed on the final tree, including fmt, Clippy
  `-D warnings`, cargo-deny, stable and MSRV builds/tests, and the user-guide
  check.
- No authority service or real company home was contacted or used.

## What was not done or is not covered

- No journal schema or storage change; trial homes from the previous build
  remain readable.
- Cross-document merge is intentionally not offered in the first version; no
  new combined-document operation was designed.
- The stale-snapshot error message retains ids/hashes for diagnosis (the error
  points to `voucher show 1 --json`); the readable text commands do not.

## Review

One focused `/llm-review` by `gpt-6-astra` (call
`3c52c1e1fd7d4427b0afe8a5bec25add`, attempt
`842422d8fc6a45839f8695578424bca6`, role finder) found F1 (slot-filtered
history misreported splits/merges), F2 (show/history text leaked raw IDs) and
F3 (split/merge content hid document-date changes). All three were confirmed
locally and fixed in `433eb9d3`; [review.md](review.md) and
[assessment.md](assessment.md) are beside the issue. Model-performance receipt
`2026-12-28-llm-review-voucher-trial-readability`.

## Acceptance criteria

- [x] Text output says states in words: no `v1`, `retired v2 retired`, `reversal v1`, `voucher none` or changeset kinds such as `voucher_change`. A changed voucher is spoken of by its number. Versions, IDs and hashes stay in `--json`.
- [x] `voucher history` and `voucher changes` show local time to the second and what changed in the content (account, amount, VAT, date), not only that an entry was retired and created.
- [x] `voucher numbers` gives one reason per retirement and, when a number returned through an undo, its present state only.
- [x] `voucher verify` counts live vouchers, and separately the entries in the chain.
- [x] The practice script prints the commands and messages of each case, so that its transcript can be read as documentation.
- [x] Two vouchers from different documents: decide with an example (an invoice and its credit note, two receipts of one purchase) whether merging should be possible in the first version, and write the reason in the plan. Today it is refused.
