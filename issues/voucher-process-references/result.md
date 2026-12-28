# Result — voucher-process-references (R5)

## What changed

The gated editable-voucher journal (schema v12 on fresh gate-on homes) now
carries process references, dependency gates and its own year attribution and
year seal. Gate-off homes keep schema v9 and every existing legacy path
unchanged; no user command, report format or real-home migration is added.

- **Schema and writer (`voucher_process.rs`, `voucher_year.rs`, `voucher_journal.rs`)**:
  `process_effect` stores the producer, run/effect/resume key, exact entry
  snapshot, pending/completed state and origin changeset in the same
  changeset as the posting (`voucher.create` + `number.assign` +
  `process.effect`). `voucher_dependency` records obligations, matched
  receipts, attributions, payroll keys, corrections and year-close output;
  `journal_attribution` records ID-based attributions. All new operations go
  through the one journal writer with the existing savepoint, rejection log,
  sidecar lock, checkpoint publication and crash points.
- **Process effects and reuse**: `create_process_voucher` persists the binding
  atomically; `complete_process_effect` and `release_process_dependency` replay
  idempotently (only an `Obligation` may be released). A repeated run resolving
  a key after an edit sees the document's current live entries, never a retired
  original; when it names dependencies not yet recorded and the document has
  one live entry, `process.adopt` records the pending effect and missing
  dependencies atomically against that exact snapshot, while split or retired
  documents refuse and name the recorded run to resume.
- **Dependency gates**: every generic change that retires an entry (edit,
  split, merge, void, undo, rebook, bank dismissal) refuses with
  `DEPENDENCY_PROTECTED` while a pending/completed process effect or an open
  dependency protects it, naming the run/effect, obligation, matched candidate,
  payroll key, attribution year or correction and the way forward. Corrections
  and rebooking remain the way forward; no R5 operation replaces a protected
  voucher, so no dependency-transfer API was added.
- **Year attribution and year seal**: legacy numeric attribution rows remain
  frozen and are bound as a prefix by every changeset header; new attributions
  are ID/year/run/exact-snapshot `year.attribute` ops with uniqueness across
  both logs. `define_fiscal_year` and `seal_year` now work on a journal home;
  `year.transition` atomically writes the year transition row, authoritative
  year row, optional asset register and the ordered `source_members`,
  `opening_members` and `opening_input` statements fold, deriving the required
  sealed period coverage from the calendar and active periods.
- **Independent verifier**: `journal_process_verifier.rs` independently reads
  the tables and change log to replay process effects/adoptions/completions/
  releases, dependency projection, journal attributions with legacy-prefix and
  cross-log uniqueness checks, fiscal-year definitions against historical
  active periods, year transitions (hashes, predecessor, period coverage,
  source/opening members and opening inputs), and protection on retire/rebook/
  undo paths; materialized projections are compared both ways.
- **Process integration**: capture-receipt and hunt-receipts seal through the
  gated journal when enabled, record pending effects and dependencies, complete
  them on resume, and pin matched intake candidates by snapshot; matched
  candidates keep their record on rehunt/discard and gate-off candidate JSON
  keeps its old shape. `expense_claim` opens whichever existing store a home
  uses and `vouchers_attaching` indexes attachments across live document parts.
  `close_year` only swaps to the engine's gated ledger and delegates new journal
  logic to `close_year_journal.rs`, keeping the existing legacy flow intact.
  `obligation` resolves release the ledger obligation dependency. `payroll
  compute`/`VoucherProposalContext` are journal-aware and report current
  entries after edits; payroll-key vouchers are protected. The legacy
  `run-payroll` run stays readable only as before.

## How it was verified

- Full gate: `scripts/ci-local.sh` green through the required memory-queued
  wrapper (fmt, clippy `-D warnings`, cargo-deny, user-guide check including
  site build and practice month, stable and MSRV workspace build/tests,
  3,278 passing test results across the runs, 0 failures). `cargo fmt --all`
  and `cargo clippy --workspace --all-targets -- -D warnings` also clean.
- Ledger suite (236 integration + 74 unit tests) includes new
  `voucher_process_refs.rs` tests for atomic process effects and completion,
  protected release refusal, key lookup after edits, `process.adopt` reuse,
  rebook-once and undo after late attachment, payroll-key protection and
  proposal context, live-part attachment indexing, year definition replay,
  two non-calendar definitions followed by a calendar quarter, cross-source
  attribution folding/frozen-prefix refusal, journal-vs-legacy close-package
  hash/figures equality, verifier tamper refusal, year attribution crash
  points, and the extended randomized source-document oracle (process creates,
  completion, dependency releases, attributions and journal year seal). The
  existing R4a/R3/R2 suites remain green.
- Process suite (305 tests) adds gate-on journal integration tests where the
  capture and hunt crash tests append the gate answer and call the `resume_*`
  functions, plus obligation release, matched-receipt protection, rehunt/discard,
  gate-off JSON shape, and a full journal-home close-year run whose archived
  statements equal the legacy home's.
- Reviews (stored beside the issue):
  - Focused `/llm-review` with `gpt-6-astra` (call
    `36f957dad09d4ba9942e848371de4895`, attempt
    `834de5ef40c14b17a5bba333b0321d84`, role finder at commit `f1d9e66`) found
    four confirmed defects (permanent dependency release, natural-key reuse
    dropping new dependencies, legacy attribution frozen-prefix gap, legacy
    same-year replay source). All fixed in `f3731f2` with regression tests;
    `review.md`, `assessment.md`/`.json`.
  - Independent `/llm-review` with `claude-opus-5-6` (call
    `495fe3229b5e48f090bcde8db8a8da8e`, attempt
    `d00792c37594436fa6d34ae66f4dd565`, role verifier at commit `f3731f2`) on
    dependency gates, crash recovery, attribution and verifier confirmed the
    first fixes and found six further defects (historical year-definition
    period state, repeated capture obligation adoption, seal period coverage
    trust, missing payroll dependency replay, matched-record loss on rehunt,
    gate-off intake JSON shape). All fixed in `a47043a` with regression tests;
    `review-opus.md`, `assessment-opus.md`/`.json`.
  - Model-performance record `2026-12-28-llm-review-voucher-process-references`;
    `review-quality.py status` shows both calls `logged` with that receipt.
- No failed or incomplete tool, command or review step occurred.

## What was not done or not covered

- No R6 report/export format work, no R7 user commands, and no R8 v9-to-journal
  migration; the gate stays closed for real homes. The schema v12 journal is
  fresh-only (gate-on tests); a v11 trial store is not converted.
- No user guide, `--help`, error-code catalogue row, bundled skill or
  `CHANGELOG.md` change: no user command exposes the gate or the new error code
  (`DEPENDENCY_PROTECTED`) in this slice.
- The legacy `run-payroll` run still has its stored-run code path but is not
  reworked for gate-on homes; `payroll compute` and the proposal context are the
  protected live path.
- A dependency-transfer API for replacing a protected voucher is deliberately
  absent: no R5 process operation replaces one; corrections and rebooking are
  the way forward.

## Decisions for later review

1. **`process.adopt` changeset for repeated runs with new dependencies.**
   Rather than returning an informational reuse that leaves a newly matched or
   obligated voucher unprotected, a repeated run whose binding names missing
   dependencies records them (and its own pending process effect) atomically
   against the single current live entry. Split or retired documents refuse and
   name the recorded run instead; alternatives were refusing all reuse (blocks
   legitimate recovery) or silently ignoring new dependencies (drops
   protection).
2. **Only obligations are releasable.** Payroll, attribution, correction,
   matched-receipt and year-close dependencies are permanent. The alternative
   of releasing any dependency let a caller strip protection and produce an
   unverifiable home.
3. **Frozen legacy attribution prefix bound in every changeset header.** Fresh
   v12 homes have an empty legacy table; a migrated home's rows must exist
   before the first journal changeset, whose header binds their exact head, and
   no later changeset may move that head. This keeps old/new attribution folding
   while rejecting illicit appends. R8 can populate the prefix before the first
   changeset during the explicit migration.
4. **Year seal binds source and opening snapshots, and derives period
   coverage.** The transition op records the ordered live entry snapshots for
   the statement year, prior-year opening members and the prior year's
   head/statements input; both writer and verifier derive the required sealed
   month/quarter coverage rather than trusting a caller list.
5. **Dependency transfer is refused, not silently approximated.** Protected
   vouchers refuse generic edit/split/merge/void/undo/rebook/bank dismissal;
   the refusal names the dependency and the correction/rebook/resume route. No
   R5 process performs a permitted replacement, so no transfer surface was
   added ahead of need.
6. **Journal year definition/sealing dispatch lives in `voucher_year.rs`;**
   close-year process changes stay local (`open_ledger`, new
   `close_year_journal.rs` helper) so parallel changes to `close_year.rs`
   remain easy to integrate. Legacy close-year code path is unchanged.
7. **Payroll proposal context remains read-only and store-aware.** It detects
   an existing journal home without enabling a legacy conversion, reports
   current live entries after edits, and keeps gate-off messages/bytes
   unchanged; `Intake` omits the new field when absent for the same reason.

## Acceptance criteria

- [x] The R5 row's completion criterion and required tests hold, each with a test.
- [x] A crash between posting and its dependent effect is completed on resume, never repeated and never lost.
- [x] A voucher that a process produced or that an open effect depends on cannot be changed, undone, split or merged past that dependency; the refusal names the run or obligation and the way forward.
- [x] A resumed or repeated run finds its voucher by the original key also after the voucher was edited, and reports the current entries. It never posts again and never takes a retired entry for the current one.
- [x] The independent verifier folds old and new attributions and refuses a second one for the same voucher.
- [x] A fiscal year can be closed and sealed on a journal home, with the same figures as on a legacy home with the same books.
- [x] With the gate off nothing changes.
