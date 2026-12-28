# Review — voucher-edit-process-output (R5a) focused review

- **Finder:** `gpt-6-astra` (call `651bd0f7dd574a3cb3195b7493edd69f`, attempt `4d896352e4c2450d85973c8ebe30459b`, role finder)
- **Mode:** focused `/llm-review`, local evidence checking by the host agent; no verifier called for the finder pass
- **Head reviewed:** `0fe3903` (fixes landed in `ea76c8e`)
- **Generated:** 2026-12-28T19:30:00Z

## Findings

### F1 — Undo verification does not require released dependencies to be restored

**Severity:** must-fix · **Confidence:** high
**Location:** `crates/ledger/src/store/journal_process_verifier.rs:2189–2269`

- **Claim:** `changeset.undo` records the target but does not derive its required
  dependency restorations. Validation checks `dependency.restore` only when
  present, so an undo of a void that released an obligation can omit the restore
  and remain live without reopening the obligation.
- **Evidence:** the undo target carries `dependency.release`; replay accepted the
  absence of a restore and the projection stayed released.
- **Failure mode:** tampered undo drops the obligation silently.
- **Fix:** derive the required dependency restorations from the undo target and
  require each to be restored exactly once to its recreated prior input.
  Fixed in `ea76c8e` with `verifier_refuses_receipt_release_during_an_edit_and_missing_undo_restore`.

### F2 — Reconciliation silently drops missing obligation records, hiding close blockers

**Severity:** must-fix · **Confidence:** high
**Location:** `crates/process/src/journal_refs.rs:308–310`, `339–341`

- **Claim:** reconciliation turned every `get_raw` failure into `Ok(())`; a
  missing obligation file disappeared from the obligation list and close
  blockers while the journal held an open obligation dependency.
- **Failure mode:** crash after capture commits its voucher/open obligation but
  before the obligation file is written; listing obligations reported none.
- **Fix:** missing or unreadable process records now fail dependent reads closed
  with the dependency/run identifier instead of being skipped; nothing is
  fabricated. Fixed in `ea76c8e`; the capture crash test asserts the missing
  record is reported before resume.

### F3 — Dependency-bearing edits break nested undo

**Severity:** must-fix · **Confidence:** high
**Location:** `crates/ledger/src/store/voucher_journal.rs:4268–4285`

- **Claim:** undo required `current.last_cs == target_changeset_seq` and full
  equality with the target's historical dependency output, while a prior nested
  undo attaches the dependency to a fresh slot representative and records the
  undo changeset as `last_cs`. The four-operation sequence A→B→C, undo C, undo B
  refused the second undo.
- **Fix:** undo accepts the current live representative of the target output's
  slot when the slot still originates from the target and the dependency is
  open there; the restore verifier matches the target transfer by slots rather
  than obsolete physical entry IDs. Fixed in `ea76c8e` with
  `nested_undo_restores_dependencies_through_fresh_slot_representatives`.

### F4 — Split changes an obligation's amount/counterparty without its required disposition

**Severity:** must-fix · **Confidence:** high on behavior, medium on contract interpretation
**Location:** `crates/ledger/src/store/voucher_process.rs:1582–1590`

- **Claim:** split accepted `Follow` implicitly when the named part changed the
  obligation's amount or counterparty, unlike edit and merge.
- **Fix:** split now compares the original draft with the selected output and
  requires an explicit `ObligationDisposition::Follow` (or `Settle { reason }`)
  when amount/currency or counterparty changes; routing alone is not consent.
  Fixed in `ea76c8e` and covered by the split/merge test.

### F5 — Replay accepts receipt release during edit, despite the void-only rule

**Severity:** must-fix · **Confidence:** high
**Location:** `crates/ledger/src/store/journal_process_verifier.rs:1480–1546`

- **Claim:** replay validated only kind-compatible release actions, not the
  operation shape; a matched-receipt release in an edit was accepted although
  only a void may unmatch or discard.
- **Fix:** replay now checks the replacement shape: receipt releases and
  obligation `ended` require a void (no create), while `settled` requires a
  replacement entry. Fixed in `ea76c8e` with
  `verifier_refuses_receipt_release_during_an_edit_and_missing_undo_restore`.

## Unresolved uncertainty

None after local checking and fixes. The finder requested `git diff
fb9c760..HEAD` for provenance; the host agent supplied local evidence from the
checkout and tests instead, and all five claims were confirmed against the code.

## Dropped candidates

None (0 dropped).

## Coverage

Read the R5a diff, ledger writer/verifier/process modules, process reconciliation
and E2E tests; ran the focused ledger and process journal test suites and the
full ledger/process integration suites. No tests were run by the reviewer model.
