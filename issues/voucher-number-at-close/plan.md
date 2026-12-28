# Plan — voucher-number-at-close (R3)

This is the implementation plan for slice R3 of `issues/editable-vouchers/plan.md`.
It adds the conditional number preview and assigns permanent numbers only inside
the `Closing → Sealed` posting-period transition on a gated journal home. Gate-off
homes keep the v9 store and embedded legacy numbers unchanged; no user command
enables the journal gate (R7/R8).

## Modules and dispatch

R4 is built in parallel and also extends `voucher_journal.rs` and
`journal_verifier.rs`, so R3's operations and replay live in new modules:

- `crates/ledger/src/store/voucher_numbering.rs` — preview computation, close
  approval binding, period-transition changeset operations and number assignment,
  plus the journal writer entry points. It calls the shared period-transition
  validation extracted in `sqlite_fiscal.rs` so journal and legacy homes accept
  and refuse exactly the same period edges.
- `crates/ledger/src/store/journal_numbering_verifier.rs` — the verifier's own
  independent replay of period transitions and number assignments. It reads the
  SQLite rows itself and decodes content dates itself; it does not call the
  writer's preview, assignment or period-transition code.
- `crates/ledger/src/store/voucher_journal.rs` — dispatch only: share the writer
  primitives with the new module, allow `period_change` changesets, update the
  in-memory registry on `number.assigned` for exact derived-state equality, and
  attach the read view's preview. No numbering/order logic lives here.
- `crates/ledger/src/store/journal_verifier.rs` — dispatch only: call the
  independent numbering verifier, accept `period_change` headers and
  `period.transition` operations, and accept a recorded owner `ClosingAuthority`
  in historical posting-gate replay. No numbering/order logic lives here.
- `crates/ledger/src/store/sqlite_fiscal.rs` — one extraction: the existing
  `transition_period` checks and row writes become
  `transition_period_in_tx(conn, req) -> Applied | Refused`; the legacy method
  keeps its transaction/rejection/commit shell, and the journal writer calls the
  same function inside its savepoint. `transition_period` on a journal home
  dispatches to the new module. Fiscal-year transitions/definitions and
  attribution stay refused on journal homes (R5 opens attribution; R3 does not
  need year definition for period tests).

## Operations added

Every accepted period transition on a journal home is one changeset with header
kind `period_change`, written inside the same `BEGIN IMMEDIATE` transaction as
the period row/transition insert, and announced by the normal pending/committed
checkpoint publication:

1. `period.transition` (op id null, always index 0): records the exact
   transition row: period, global transition seq, per-period seq, prev hash,
   transition hash, from/to state, owning run, filing fields when present,
   actor/time, `old_h` (seal only) and `close_inputs_hash` (seal only). The
   header carries `period_transition` with the same exact sequence/hash/period/
   from/to/run/old H/close input digest, and its `period_head` is the log head
   read in the lock before the transition. For `Closing → Sealed` the changeset
   also carries, after the transition op and in rank order,
2. `number.assigned` (op id = voucher ID): one per live unnumbered member of the
   closed posting period, payload binding `(id, version, content_seq, content
   hash, number, period, old_h)` plus the exact registry before/after rows.

Operations opened by this slice:

- `begin_close` (`Open → Closing`): transition boundary, no numbers.
- `seal_period_with_approval` (`Closing → Sealed`): transition boundary +
  exact ranked assignments. It requires the caller's preview-bound approval
  and refuses a stale one. On a journal home the old `Ledger::seal_period`
  path refuses this edge instead of silently building a fresh approval, so no
  journal caller can assign numbers outside an approved image.
- `reject_close` (`Closing → Open`): transition boundary, no numbers.
- `reopen_period` (`Sealed → Open|Closing`): transition boundary, assignments
  retained.
- `file_vat`, `file_vat_with_receipt`, `file_vat_manually`,
  `replace_vat_filing` (`Sealed → Sealed`): transition boundary, no numbers.
- Owner-authorized journal postings: `create_voucher_with_authority` and
  `revise_voucher_with_authority` accept a `ClosingAuthority`; the op payload and
  intent digest record `(authority run_id, period)`, the gate accepts a Closing
  posting only for that owner, and the verifier replays the same historical
  owner check. Ordinary journal create/revise remain authority-less.

## Preview and approval

- `Ledger::period_close_preview(period)`: one read transaction gives the
  changeset snapshot head, current max permanent number `H` over all registry
  rows (including void tombstones), and every live voucher of the period in
  `(posting_date, created_cs, created_idx)` order. Unnumbered live members get
  the conditional label `~<period>:<H+rank>`; already numbered members show
  their permanent number and no preview. No preview is stored, reserved or
  returned as `final_number`. `JournalVoucherView.preview` is this separate
  read-only object for a live unnumbered voucher whose posting period is open or
  closing; history, exports, reports and content bodies never carry it.
  Per-voucher previews resolve the calendar year's active coverage (month or
  quarter) using the same overlap rules as period transitions, so an inactive
  month remnant cannot split an active quarter and a new April voucher previews
  in Q2 when Q1 is sealed. Already numbered members are never numbered again
  through a month/quarter overlap. The preview also embeds the exact approval
  binding from the same read; the close content hash binds that approval and the
  period head but excludes the informational global changeset snapshot head, so
  an unrelated posting elsewhere does not invalidate an approved image.
- `Ledger::period_close_approval(period)`: binds period, expected transition
  predecessor `(state, owning run, period head seq/hash)`, `H`, ordered live
  `(id, version, content_hash, existing final number or null)` including already
  numbered members, and optional existing close-inputs hash. Process close uses
  the approval embedded in the preview it checked against the gate, never a
  fresh re-read.
- `Closing → Sealed` rechecks ownership, the period CAS, verified journal
  (independent verifier inside the same transaction before mutation), approval
  equality, H, ordered members and overflow (`H + members <= i64::MAX`). Any
  mismatch is a domain refusal: nothing changes except a hash-chained rejection
  and its checkpoint. Numbers are written null → H+rank with a CAS per member;
  no content row or version is created.

## Crash points and retries

The new writer uses the same transaction, savepoint, rejection and checkpoint
bodies and the same injectable crash points as R2:

| Crash point | After recovery |
|---|---|
| before commit (including crash after pending publish) | DB still equals previous checkpoint; pending is discarded; period state, registry numbers and changeset log are all absent |
| after commit before promotion | pending equals the committed DB and is promoted; period transition and all its numbers (or none) are present atomically |
| refusal before rejection commit | nothing changed; no rejection |
| after rejection commit before promotion | pending has new rejection head and is promoted; only the rejection row appears |

An exact retry of `seal_period_with_approval` with the same request ID returns
the recorded transition/assigned-number result from the stored changeset before
inspecting current period/registry state. Same request ID with another intent is
refused and logged. A crash can therefore leave only an open/Closing period
without numbers or a Sealed period with all ranked numbers.

## Independent verifier proof

`journal_numbering_verifier.rs` independently reads changesets, period
transitions and voucher content, then replays all changesets in order:

- every `period.transition` op matches the next unclaimed `period_transition`
  row by global seq, period, per-period seq/prev hash/hash, from/to, run, time
  and filing fields; the header `period_transition` object and pre-transition
  `period_head` agree; no transition row is unclaimed and no op invents one;
- for every `Closing → Sealed` transition, recompute `H` as the maximum
  permanent number over all vouchers (including void) at that moment, recompute
  live membership from the then-current content posting dates, sort by
  `(posting_date, created_cs, created_idx)`, and compare the ordered
  `number.assigned` ops against exactly the live unnumbered members with numbers
  `H+1..`; this rejects omitted, duplicate, early, reassigned and swapped
  assignments even when the resulting number set is still a dense `1..N`;
- each changeset's `period_head` equals the exact transition head left by all
  preceding changesets, and each `period.transition` row is claimed once with
  its exact sequence/hash, from-state continuity, legal edge, predecessor owner
  for owner-bound edges and matching `after_period` view;
- `number.assigned` updates only `final_no` on a live unnumbered voucher and may
  not appear outside a `Closing → Sealed` changeset; any later reclose assigns
  only new live unnumbered members and leaves old assignments intact;
- final expected `final_no` values equal the materialized `voucher_registry`
  table both ways.

The main verifier's exact-state equality still compares every registry column;
its small dispatch only applies the already-verified `final_no` change.
