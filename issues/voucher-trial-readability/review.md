# Review — trial voucher readability

- **Finder:** `gpt-6-astra` (call `3c52c1e1fd7d4427b0afe8a5bec25add`, attempt `842422d8fc6a45839f8695578424bca6`, role finder)
- **Mode:** focused `/llm-review`, local evidence checking by the host agent; no verifier called (routine, all findings settled locally)
- **Head reviewed:** `8c929ac1` + working tree of the issue (committed with fixes in `433eb9d3`)
- **Generated:** 2026-12-28T19:35:00Z

## Findings

### F1 — Slot-filtered history misreports splits and merges

**Severity:** must-fix · **Confidence:** high
**Location:** `crates/cli/src/voucher_change.rs` (`history_human`)

- **Claim:** History inferred the operation from the selected slot's events, so a split appeared as `edited #4` (hiding #7) and a merged-away slot appeared as `voided`.
- **Evidence:** `detail_for_selector` returns only the selected slot's entry IDs. `history_human` rebuilt transitions from those events alone, so for a split its one retire and one create looked like an edit, and merge's one retire looked like a void.
- **Fix:** `voucher history` JSON now carries the complete changeset transitions for each changeset touching the selected slot, and the text formatter renders those full changes and content diffs. A split now reads `split #4 into #4, #7`; a merge reads `merged #4, #7 into #4`. Fixed in `433eb9d3` with a CLI regression.

### F2 — Successful text output still exposes voucher IDs

**Severity:** should-fix · **Confidence:** high
**Location:** `crates/cli/src/voucher_change.rs` (`show_human`, `history_human`)

- **Claim:** `voucher show <id>` printed the raw ID in the history hint, and a reversal history heading fell back to the raw ID selector.
- **Evidence:** `show_human` interpolated the caller's selector into `see voucher history {selector}`; the history title fell back to `selector` when entry had no number. `resolve_selector` accepts IDs, so these paths are reachable.
- **Fix:** Numbered vouchers use their resolved number in the history hint; reversal headings use `reversal of #N`; no raw selector/ID is printed. Fixed in `433eb9d3`.

### F3 — Split/merge content output hides document-date changes

**Severity:** should-fix · **Confidence:** high
**Location:** `crates/cli/src/voucher_change.rs` (`content_block`)

- **Claim:** The multi-entry content block printed only `posting_date`, so a split or merge with a changed `document_date` showed no date change.
- **Evidence:** `content_change_lines` compared both dates only on the one-before/one-after path; `content_block` used for split/merge/undo printed only the posting date. Split validation does not require equal document dates.
- **Fix:** `content_block` labels both dates whenever they differ (`document 2026-03-14, posting 2026-03-13`). Fixed in `433eb9d3` with a regression splitting #3 with a corrected document date.

## Unresolved uncertainty

None.

## Dropped candidates

None.

## Coverage

Reviewed the text formatters for trial show/change/history/changes/numbers and
verify, the CLI history/changes JSON enrichment, the ledger entry-state body and
reversal target number fields, the new text regression, the practice script
transcript and guide/skill wording. The host ran the focused CLI tests, the
practice script and the lints; no authority service or real company home was used.
