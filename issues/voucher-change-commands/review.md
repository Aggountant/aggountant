# Review — voucher-change-commands (R7) focused review

- **Finder:** `gpt-6-astra` (call `a57284ab742447438ea94de738cd9a0b`, attempt `5e1bc3895e0f4c12aa2fd5d53882e76d`, role finder)
- **Mode:** focused `/llm-review`, local evidence checking by the host agent; no verifier called for the finder pass
- **Head reviewed:** `9e7e67789b3979eec9f4f3e7369574c9003d6a75`
- **Generated:** 2026-12-28T18:30:00Z

## Findings

### F1 — Approval does not bind the previewed book state

**Severity:** must-fix · **Confidence:** high
**Location:** `crates/cli/src/voucher_change.rs:570–584,681`

- **Claim:** Apply can succeed after the state underlying the approved preview has changed.
- **Evidence:** `change_hash` hashes only stdin JSON. Apply compares that input hash and then calls `execute_change`; it does not bind the previewed journal head or number allocation. The target snapshots are protected, but not the rest of the preview (for example a split whose new part would receive number 7 could get number 8 after another voucher was recorded).
- **Failure mode:** The applied change differs from the before/after, VAT and month figures the user approved.
- **Fix:** Bind the approved hash to the input and the journal state head, recheck under lock, keep request identity separate, and let an already recorded request replay before state drift is rejected. Fixed in the following commit with a CLI regression.

### F2 — Replayed dry runs calculate a fictitious financial change

**Severity:** must-fix · **Confidence:** high
**Location:** `crates/cli/src/voucher_change.rs:636`; `crates/ledger/src/lib.rs:1694–1721`

- **Claim:** A repeated request that will do nothing can report changed VAT and month-result figures on dry run.
- **Evidence:** `preview_change` returns the original changeset with `replayed: true`; the CLI still calls `journal_change_impact`, which applies the historical touched slots to today's live entries. After undo, replaying the original void's dry run wrongly shows the restored expense disappearing.
- **Failure mode:** The dry run shows a figure that applying the same request would not produce.
- **Fix:** Treat replayed dry runs as no-ops against the current books: after equals before and no VAT/month effect is reported. Fixed in the following commit with a CLI regression.

## Unresolved uncertainty

None.

## Dropped candidates

None.

## Coverage

Reviewed the R7 CLI commands, trial opening and guards, ledger journal reads/preview/impact, reports and export number bridge, practice script, guide and skill files. No builds or tests were run by the finder; the host had run the focused CLI tests and the practice script.
