# Plan — voucher process references (R5)

This slice makes the gated journal's processes refer to vouchers by exact entry
snapshot and permanent ID, protects vouchers that a process or an open
dependency relies on, and gives the journal home its own year attribution and
year seal. The gate stays a library opening parameter; gate-off homes keep
schema v9 and every existing code path. No user command, report format or
real-home migration is added here (R6–R8).

## What processes name today (from the code)

* `process/src/capture_receipt.rs`: effect `seal-voucher` seals with natural key
  `capture:<period>:<draft_sent_hash>` and notes `voucher #<number> sealed`;
  effect `obligation` then creates `obl-<run_id>`. A crash between the two
  leaves the voucher live and the obligation missing; resume reseals by key and
  creates the obligation. The voucher is produced by the run and the open
  obligation depends on it.
* `process/src/hunt_receipts.rs`: effect `seal:<bank>:<txn>` seals with natural
  key `voucher-match:<bank>:<txn>` (= intake candidate id), then
  `Intake::mark_matched` marks the candidate; a crash between them leaves the
  candidate pending with the voucher live. A matched receipt is evidence and is
  not removed; a repeated hunt of the same transaction reuses the key.
* `process/src/intake.rs`: `MatchCandidate` stores the derived match and
  `status` (`pending|matched|discarded`) but no voucher ID/snapshot or current
  entries. `matched` must pin the exact entry snapshot and report current live
  entries.
* `process/src/expense_claim.rs`: `review_draft` asks
  `Ledger::vouchers_attaching` for receipts already booked. On a journal home
  this must index attachments across all live parts of a document and not
  decode a legacy voucher body.
* `process/src/run_payroll.rs`: the legacy Run is disabled from computing new
  wages and only needs stored runs to stay readable; no new voucher is sealed
  by it. Its existing seal path stays for gate-off homes only.
* `cli/src/payroll.rs` + `Ledger::voucher_proposal_context`: `payroll compute`
  is the live path. It asks whether an accrual/payment natural key is already
  sealed and checks the exact replay/post gate. On a journal home a key edited
  1→1 or split must resolve to the document's current live entries, never to
  the retired original entry; a payroll voucher (natural key `hourly-pay:...`)
  is protected from generic change.
* `process/src/close_year.rs`: effects seal `closeyear:<year>:dep:*`,
  `...:acc:*` and `...:corr:*` vouchers with `Ledger::seal` and then
  `Ledger::attribute_adjustment(sealed.number, year, run_id, actor)`, and
  finally `Ledger::seal_year(...)`. Attributions and year seal currently refuse
  on a journal home; the process opens `Ledger::open` rather than the engine's
  gated handle.
* `process/src/lib.rs` (close-period integration): period close already uses
  the gated preview/approval writer; its approval binds exact ordered members.

## Operations added

**Journal schema v12 (fresh gate-on homes only; no v11 converter — the epic
defers every migration to R8):**

* `process_effect(run_id, effect_key, resume_key, producer, kind, entry_id,
  document_id, slot_id, snapshot_version, snapshot_hash, state
  pending|completed, origin_cs, completed_cs)` — the producer/run key/exact
  snapshot/pending effect persisted in the same changeset as the voucher.
  `pending` protects through crash recovery; a completed row remains the
  permanent process-output record.
* `voucher_dependency(dep_id, entry_id, document_id, slot_id, snapshot_version,
  snapshot_hash, kind Attribution|Obligation|MatchedReceipt|Proposal|Payroll|
  YearClose|Correction, reference, state open|released, origin_cs,
  released_cs)` — explicit dependencies. Obligations are open until resolved;
  attributed entries, matched receipts, payroll proposals, structured
  corrections and year-close outputs are permanent.
* `journal_attribution(seq, entry_id, document_id, slot_id, number,
  snapshot_version, snapshot_hash, effective_year, run_id, actor, ts,
  origin_cs)` — ID-based attributions. Legacy numeric
  `adjustment_attribution` rows stay frozen byte-for-byte with their hashes.

**Writes through the one journal writer** (`apply_change` savepoint, rejection
log, sidecar lock, pending/trusted checkpoint crash points 1–4 and 11–14):

* `Ledger::create_process_voucher` — writes `voucher.create` +
  `number.assign` + a null-id `process.effect` op in one changeset, recording
  producer, run/effect/resume key, exact snapshot and dependency specs. A
  natural key already bound to the same content is not posted again: it returns
  the original binding and the document's **current** live entries (relocated
  by `journal_lookup_key`), never the retired original. When a repeated run
  names dependencies not yet recorded and the document has one live entry, a
  `process.adopt` changeset records the pending effect and missing dependencies
  against that exact snapshot; split or retired documents refuse and name the
  recorded run to resume. Different content is `IDEMPOTENCY_KEY_REUSE`.
* `Ledger::complete_process_effect` — null-id `process.completed` op moves
  matching pending rows to completed; an already-completed call replays the
  recorded changeset without a new one.
* `Ledger::release_process_dependency` — null-id `process.release` op releases
  an open `Obligation` dependency only (permanent kinds are refused);
  already released replays.
* `Ledger::journal_lookup_key` — resolves key → original entry → document and
  returns the original snapshot plus the ordered current live entries and
  whether the original was retired.
* Automatic dependencies at create: a structured correction entry gets
  `Correction`; a key starting `hourly-pay:` gets `Payroll`. Correction targets
  keep the existing `voucher_link` protection.
* `Ledger::attribute_journal_voucher` (exact snapshot) and the journal dispatch
  of `Ledger::attribute_adjustment(number, ...)` — null-id `year.attribute` op
  inserts the ID attribution row and a permanent `Attribution` dependency.
  Same entry/year replays; a different year or a duplicate across the legacy
  numeric log is refused (`year.attribute` uniqueness and the verifier both).
* Journal `Ledger::define_fiscal_year` — null-id `year.define` op appends a
  fiscal-year definition after the same move/recorded-state/active-quarter
  checks; existing definitions replay.
* Legacy numeric attribution rows are a frozen prefix: every changeset header
  binds the same `attribution_head` and the final legacy table must equal it;
  rows existing before the first journal changeset (migration) are folded with
  new ID attributions.
* Journal `Ledger::seal_year` — null-id `year.transition` op writes the
  transition row, year row, optional asset register and the ordered
  `source_members` (effective year == year), `opening_members` (effective year
  < year) and `opening_input` (prior fiscal-year state/head/statements hash)
  in one changeset. Required subperiods must be Sealed; second seal refuses the
  Open→Sealed CAS.

**Dependency gate on every generic change** (edit, split, merge, void, undo,
rebook, bank dismissal): before retiring an entry the writer refuses with
`DEPENDENCY_PROTECTED` naming the run/effect (pending or completed), the open
obligation, the attributed year, the matched receipt or the payroll/proposal
key, and states the way forward (resume/resolve the dependency or post a
correcting voucher). Corrections and rebooking remain the ways forward; no R5
process operation replaces a protected voucher.

**Read/dispatch fixes:**

* `Ledger::vouchers_attaching` on a journal home indexes the attachment hashes
  of every live part of a document (body attachment plus evidence rows); a
  receipt attached to one part finds all live parts.
* `Ledger::voucher_proposal_context` / `payroll compute` read journal entries
  read-only: lookup by key yields current live entries and the original exact
  snapshot; the gate-off legacy path and messages stay unchanged.
* `process/src/close_year.rs` only swaps `Ledger::open` for `self.open_ledger`
  and calls new small modules; all new logic lives outside it.

## Crash points and what each leaves

| Crash | Journal home state | Resume |
|---|---|---|
| after process voucher changeset commits (pending), before dependent effect | voucher live with `process_effect.state=pending` and explicit dependency; no dependent obligation/intake marker/attribution | exact request replay or natural-key reuse returns current entries; dependent effect is created idempotently; `process.completed` then marks the effect done |
| after dependent effect, before `process.completed` | dependency exists (e.g. obligation or intake matched), pending row remains and still names the run | dependent effect ensure/mark is idempotent, completion op marks done exactly once |
| after `process.completed`, before process journal success | ledger says completed, process journal lacks `EffectSucceeded` | process replays its seal/complete idempotently and appends the success event; no second voucher |
| after close-year attribution op before completion | attribution row + `Attribution` dependency exist, process effect pending | attribution same year replays, completion marks done |
| before any commit / checkpoint publish fails | none of the changeset exists; pending checkpoint is discarded on recovery | normal retry |
| after commit before checkpoint promotion | whole changeset exists; pending checkpoint equals DB and is promoted | read/recovery promotes it |
| refusal after savepoint rollback | only the chained rejection row (and checkpoint) changes | caller sees the named refusal |

## Independent verifier proof

`journal_process_verifier.rs` reads the tables and change log itself (no
writer replay helper) and proves, in changeset order:

1. every `process.effect` names a live entry created earlier in the same
   changeset with matching producer/snapshot/resume key, unique pending keys,
   and valid dependency rows; `process.completed` only completes pending rows
   with exact snapshots once; `process.release` only releases an open
   dependency once; replayed projection tables equal the log both ways.
2. every `year.attribute` names the exact live ordinary entry snapshot, its
   posting year bounds the effective year, the target year exists and no year
   at/after the effective year is sealed at that boundary; the same entry is
   attributed at most once across the frozen legacy numeric rows and the new
   ID ops (number/slot and entry identity), and seq is contiguous.
3. every `year.define` validates calendar/move/recorded-state/active-quarter
   rules against the replayed history and equals the materialized definitions
   table; every `year.transition` recomputes the year transition hash, continues
   the transition log, checks required sealed periods at that boundary,
   recomputes the ordered `source_members`/`opening_members`/`opening_input`
   from the live replayed registry and attributions, and equals the materialized
   year row and asset register; the materialized `fiscal_year` rows equal the
   folded transition log.
4. no generic retire/rebook/undo retires an entry with a process effect,
   active dependency, attributed identity or correction dependency; undo
   targets carrying process/year ops are refused.
5. the main verifier folds old and new attributions into `attribution_count`
   and rejects a second attribution for the same voucher even if dense or
   inserted directly into either table.

## Required tests

* process tests on a gate-on journal home: crash before dependent effect
  (capture obligation and hunt matched marker) converges on resume without
  reposting; protected voucher refuses edit/split/merge/void/undo naming the
  run or obligation; open obligation protects removal and period move;
  `payroll compute`/key lookup reports current entries after edit; matched
  receipt cannot be removed.
* ledger tests: attribution uniqueness across legacy numeric + ID logs and
  tamper refusal; next-year entry attributed to the closing year before seal;
  fiscal-year define/attribution/seal replay, crash boundaries and tamper;
  rebook one missing part once and undo after late evidence attachment;
  randomized source-document test extended with process effect completion,
  dependency release, attributions and year sealing.
* process close-year test on a journal home with the same books/figures as a
  legacy home; gate-off tests unchanged.
