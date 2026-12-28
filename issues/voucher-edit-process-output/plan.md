# Plan — changeable process output (R5a)

R5a implements slice R5a of `issues/editable-vouchers/plan.md`. It replaces
`voucher-process-references` decisions 2 and 5: a completed run no longer
protects the voucher it produced, and obligations and matched receipts can be
transferred, settled or released inside the same changeset as a permitted
replacement. Payroll, attributed, structured-correction and year-close output
stay closed to generic change. The gate stays closed for real homes and no
user command is added (R7); writes go only through the one journal writer,
with its savepoint, rejection log, sidecar lock and checkpoint protocol.

## From the user's side

Every walkthrough starts in a journal-home books view (`list_journal_live`)
and uses the process files under `process/runs`, `intake/` and
`process/obligations/`.

### Correct a captured receipt

1. The user captures a receipt with the wrong expense account. The run seals
   the voucher, opens the follow-up obligation and completes its effect.
   Afterwards: the voucher is live in slot 1 with number 1, the journal holds
   a completed process effect and an open `Obligation` dependency, and the
   obligation file is `open`.
2. The user asks to change the account only (the amount, buyer VAT ID and
   description stay recognisable as the same debt). The program asks nothing
   back: the voucher is in an open period, no period move occurs, and the
   obligation is not being changed in amount or counterparty. After the edit:
   the old entry is void with its reversal, a fresh entry is live in slot 1
   with number 1, the obligation dependency is open on the fresh entry in the
   same changeset, the natural key resolves to the fresh entry, evidence and
   bank links moved with it, and the obligation file remains `open`.
3. The user asks to change the amount or the buyer VAT ID while the obligation
   is open. The program must ask what happens to the obligation: it follows
   with the new amount (`Follow`), or it is settled with a reason (`Settle`).
   Without either the edit is refused by name (`DEPENDENCY_PROTECTED`, naming
   the obligation and both choices). With `Follow` the obligation stays open
   on the new entry; with `Settle` the dependency is released as settled in
   the same changeset and the obligation file becomes `resolved`.
4. The user asks to move the posting date to another period while the
   obligation is open. The edit is refused by name; an obligation is not
   silently moved to another period's books.

### Correct a matched receipt's VAT treatment

1. A receipt is matched to a bank entry: a hunt voucher is bound to its bank
   event (`bank_link`), completes its run, and has an open `MatchedReceipt`
   dependency plus its intake candidate marked `matched` with the current
   entry snapshot.
2. The user changes the VAT treatment (posting VAT code or the split between
   expense and deductible VAT) without changing the bank leg. The edit is
   allowed; in one changeset the old entry retires, the fresh entry posts, the
   matched-receipt dependency follows, the evidence attachment and bank link
   transfer, and the natural key resolves to the fresh entry. The intake
   candidate reports the fresh entry.
3. A move to another period with an open matched receipt is refused, as it is
   for an open obligation.

### Split and merge

1. Splitting a voucher with an open obligation or matched receipt must name
   the output part that carries the dependency (`transfer_target_index`, or
   `target_indices` keyed by dependency id to distribute several). The
   dependencies follow that part in the same changeset; without the name the
   split is refused and names the dependencies and the required field.
2. Merging inputs that carry two different receipts or two different
   obligations is refused by name (`DEPENDENCY_PROTECTED`, naming both
   dependent ids): joining them on one survivor would claim one document or
   debt is another. Merging with one transferable dependency transfers it to
   the survivor; if the survivor changes the obligation's amount or
   counterparty, the same explicit `Follow`/`Settle` statement is required.

### Void a duplicate invoice

1. The same receipt is captured twice, producing two live vouchers. One is a
   duplicate. The user voids it in one request, stating that the obligation
   ends with the voucher and that the matched receipt returns to the unmatched
   candidates (`Unmatch`) or is discarded (`Discard`), with a reason.
2. Without those statements the void is refused and the message says exactly
   what to add (and names the run, obligation and intake candidate). With
   them, the voucher retires, each open dependency is released with its
   action and reason in the same changeset, and the process files follow:
   the obligation becomes `resolved` with the reason, the intake candidate
   becomes `pending` or `discarded` with the reason and without a match, and
   the journal still holds the completed producer effect as history.

### Pay after an edit, and undo

1. After an edit that kept an obligation open, `obligations.resolve` releases
   the obligation dependency on the current entry and marks the obligation
   file resolved. Both agree, and the voucher can now be corrected further
   only as a normal open-period change with its settled history.
2. Undo of the edit restores the prior entry and re-attaches the dependency to
   the recreated entry in the same changeset (never to the retired ID). Undo
   of the void that ended an obligation and released a receipt restores both
   dependencies as open on the recreated entry, and reconciliation puts the
   obligation file back to `open` and the intake candidate back to `matched`
   with the restored entry.
3. If a payment (a later obligation release or bank link) or a filing/period
   close is recorded after the target changeset, undo is refused: a dependency
   changed after the target, a bank link was added later, or the posting gate
   refuses a sealed/filed period. Undo never un-pays or un-files.

### Still protected

Payroll (`hourly-pay:` keys), attributed entries (`Attribution`),
structured corrections (`Correction` and correction targets) and year-close
output (`YearClose`) still refuse edit, split, merge, void, undo and bank
dismissal with `DEPENDENCY_PROTECTED` naming the reason. A pending process
effect also still refuses and names the run to resume; only a completed effect
stops protecting.

## Design

### Dependency kinds and dispositions

Only `Obligation` and `MatchedReceipt` are transferable. Everything else
(`Attribution`, `Payroll`, `Correction`, `YearClose`, `Proposal`) is permanent:
any retirement path refuses it. `MatchedReceipt` may only be released by a
void (`Unmatch { reason }` or `Discard { reason }`); `Obligation` may settle
on edit or void (`Settle { reason }`, with void recording action `ended` and
edit `settled`) and follow when the request does not remove the voucher.
Changing the amount (total debit in the voucher currency) or counterparty
(`buyer_vat_id`) of an open-obligation voucher requires an explicit
`ObligationDisposition`; account, VAT and description edits that keep the total
and party leave the debt unchanged and follow automatically. A split names
`transfer_target_index`; a merge joining two distinct dependencies of the same
kind is refused. A period move (different posting year/month) with an open
`Obligation` or `MatchedReceipt` is refused.

The new public request companion is `DependencyDisposition` passed to
`*_with_dependencies` Ledger methods; the existing methods pass the default
and so preserve every existing call site while refusing an unstated debt
change. The disposition is part of the request digest (intent), so the same
request id with another disposition is an idempotency conflict.

### Schema v13 and journal operations

Fresh gate-on homes use schema v13 (`SCHEMA_VERSION = 13`; no converter, as
the epic defers migration to R8):

* `voucher_dependency` keeps its identity (`dep_id`, `document_id`, `kind`,
  `reference`, `origin_cs`) and gains mutable current-attachment columns
  `entry_id`, `slot_id`, `snapshot_version`, `snapshot_hash`, `state`,
  `last_cs`, `released_cs`, `release_action`, `release_reason`. The delete
  trigger stays and the update trigger forbids changing the identity columns
  or moving `last_cs` backwards; legality of each transition is replayed by
  the verifier. The projection is compared both ways with the replayed log.
* New null-id ops recorded in the same voucher changeset:
  `dependency.transfer` (`from`/`to` dependency rows, open to fresh entry in
  the same document, retired input), `dependency.release` (`from` open and
  `dependency` released with action and non-blank reason; input retired) and
  `dependency.restore` (`from`/`to` with `undo_of_cs`; undo only, restoring a
  prior input's slot with state open and cleared release fields). Existing
  `process.release` remains the standalone obligation resolve path and records
  `settled` / reason; its payload carries the new dependency columns.
* The writer validates all dispositions before retiring anything, then emits
  the dependency ops in the same changeset as the retire/reverse/create ops.
  `check_entry_change_allowed` stops naming completed process effects and
  allows transferable dependencies only when the caller (edit, split, merge,
  void, undo) has planned their transfer or release; bank dismissal and other
  untransferred paths still refuse open obligations and matched receipts.

### Undo

Undo reads the target changeset's `dependency.transfer` and
`dependency.release` ops. For each, the current dependency must still have
`last_cs == target_cs` and the expected state/attachment; a later release
(payment), transfer or other change refuses the undo. The recreated prior
entry is found by slot (the existing undo mapping), and `dependency.restore`
re-attaches the same dep_id to the fresh entry with state open (reopening a
release) in the undo changeset. An open transferable dependency on a current
output that the target did not transfer/release is refused (for example undo
of creation would remove the debt). Existing bank-link origin and posting-gate
checks continue to refuse a later payment/bank link or filing.

### Process files follow the journal

The journal is authoritative. Process reconciliation reads the dependency
projection and the key lookup through a new read-only
`Ledger::journal_dependency` / `list_journal_dependencies`, and applies the
journal state to the git-native files idempotently:

* `obligation:<id>`: open -> obligation `open`; released (`settled` or `ended`)
  -> `resolved` with the recorded action and reason; restoration clears the
  resolution and returns `open`.
* `matched-receipt:<intake_id>`: open -> candidate `matched` with the current
  journal entries under the candidate's natural key; `unmatched` -> `pending`
  with the reason; `discarded` -> `discarded` with the reason; restoration
  returns `matched` with the fresh entries and clears the reason. A release is
  applied once, keyed by its changeset in `status_changeset`, so a later
  discard or other process decision stands across reads and re-hunts. Approving
  a re-hunted natural key whose voucher was voided and released is refused
  before the gate answer is recorded, naming the undo-or-new-transaction path.
  Missing or unreadable process records fail dependent reads closed instead of
  disappearing from close blockers.

Human bank dismissal accepts the same void dispositions
(`dismiss_bank_event_with_dependencies`), so a bank-linked matched receipt can
be unmatched or discarded and the event dismissed in one changeset instead of
the two paths pointing at each other.

Reconciliation runs when process files are read (`Obligations`/`Intake`
get/list), through `ProcessEngine::reconcile_journal_dependencies`, and after
process operations such as obligation resolve. A crash after the journal
commit and before the file write therefore converges on the next read or
resume without reposting any voucher; a crash before the journal commit
changes neither. A process file missing its record is left untouched and
reported rather than fabricated from insufficient data.

### Independent verifier

`journal_process_verifier.rs` keeps its own SQL reads and replay. It replays
every dependency transfer, release and restore, validates each against the
live entry snapshot and document at that boundary, and then checks at each
changeset end that no open dependency points at a retired entry or at a
snapshot that is no longer the live entry's, and that every release has a
reason and action. It refuses a `dependency.transfer` to another document, a
release without a reason, a restore whose target did not have the matching
transfer/release, a later-change dependency undo, and (for projections) any
disagreement with the materialized table. `journal_verifier.rs` accepts the
null-id dependency ops and continues to validate undoing voucher changesets
with them.

## Tests

* Ledger tests in `voucher_process_refs.rs`: completed run no longer protects
  (pending still does naming the run); edit captured/matched voucher with
  account/VAT/description/split changes and dependency/evidence/bank-link/key
  following; amount/counterparty change refused without statement and allowed
  with Follow or Settle; split naming part and refusal without; merge joining
  two receipts/obligations refused and single transfer; void duplicate with
  Unmatch/Discard and obligation end with reasons, and refusal messages without
  them; period move refused with open obligation/receipt; undo restores after
  edit transfer and void release, refuses after later obligation release, bank
  link or filing; permanent types still refused; independent verifier tamper
  cases (dependency to retired entry, vanished/transferred to other document,
  reasonless release); crash at every writer boundary; extended randomized
  source-document test with process-produced voucher changes.
* Process tests in `journal_process_refs.rs`: end-to-end on a journal home —
  capture a receipt with the wrong account and correct it; capture the same
  invoice twice and void one with obligation/receipt disposition; match a
  receipt to a bank entry and change its VAT treatment; pay the obligation
  after an edit; reconcile after simulated crash at the process-file boundary;
  gate-off homes unchanged (schema v9, legacy path, old JSON shape).

## Simplifications and deliberate omissions

* One disposition surface for all four operations instead of per-kind APIs;
  it reuses the existing request structs and only adds companion methods, so
  unrelated call sites keep their old shape.
* No user command, CLI help, user-guide or skill change: the gate remains
  closed and R7 exposes the operations; `DEPENDENCY_PROTECTED` already exists
  in the error catalogue.
* No obligation amount/currency schema on the process `Obligation` record:
  the debt is the voucher's amount, and following means the dependency and the
  open obligation remain on the new entry; the statement requirement is
  enforced at the journal so no debt change is silent.
* No migration from v12: fresh gate-on homes only, as the epic specifies.
* `close_year.rs` is untouched; year-close output remains permanent.
