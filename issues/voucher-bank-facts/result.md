# Result: voucher-bank-facts (R4)

## What changed

- Added the R4 bank-fact journal schema in a new child module
  `crates/ledger/src/store/voucher_journal_bank.rs` (declared and schema-wired
  from `voucher_journal.rs`, keeping that shared file to dispatch):
  `bank_event` (immutable statement fact: event identity, bank reference,
  source fingerprint, account, booking/value dates, signed amount, currency,
  projection hash, first resolution and creation coordinates),
  `bank_link` (current owner voucher ID or null for an explicit dismissal,
  `origin_cs`), and append-only `bank_observation` (event, retained statement
  artifact, origin, observed time, changeset). Immutable rows are guarded by
  triggers, FKs to `voucher_registry(id)` and `changeset(seq)` are deferred for
  commit, and the existing one-state-per-ID-per-changeset index applies.
- Added the one-writer journal bank operations:
  `voucher.create` (reused R2 op for statement-sealed vouchers) plus
  `bank.record`, `bank.dismiss` and `bank.reinstate` changeset ops with
  canonical JSON payloads, request-ID retry/reuse, intent digests, savepoint
  refusals, rejection-log-only refusals, storage-error rollback and the same
  durable pending/trusted checkpoint protocol and crash boundaries as R2.
  Whole statement import is one changeset; it checks facts, exact snapshots,
  candidate/contra conflicts, bank booking-date and voucher posting-date gates,
  distinct matching account/side/currency/amount legs (numeric equality,
  different scales equivalent), unbooked status changes and observations under
  the writer lock. Nothing-changing reimports append no changeset.
- Implemented human-only `dismiss_bank_event` and `reinstate_bank_event`
  (plus `journal_bank_event`, `list_journal_bank_events`): dismissal requires
  actor kind `human`, a nonblank reason and the owner's exact snapshot, refuses
  entangled owners, and atomically voids the sole owner and nulls the link;
  reinstatement requires a human with a simultaneous exact-snapshot binding,
  restores a voucher voided by that same dismissal together with the link, or
  binds a matching live voucher. Ordinary `revise_voucher`, `void_voucher` and
  `restore_voucher` are guarded so they cannot orphan or bypass bank ownership.
- Implemented the independent bank verifier in a new child module
  `crates/ledger/src/store/journal_verifier_bank.rs` (one dispatch arm in
  `journal_verifier.rs`): own SQL reads and replay state proving fact
  immutability, exact first-binding aliases and creation coordinates, link
  changes only by first binding or human operations, distinct matching legs at
  every revision and final state, dismissal/void pairing, reinstatement/restore
  pairing, period/fiscal gates at historical header-bound state, observations
  and exact table equality both ways. `JournalVerifyReport` now counts bank
  events, links, dismissals and observations.
- Added exact-snapshot journal bank matching to the Ledger bank path
  (`bank_event.rs`) and the gated store read dispatch (`sqlite_fiscal.rs`):
  gate-on `preview_bank_batch`, `seal_bank_batch` and
  `bank_source_observations` use the journal writer/reader; bindings and
  negative `not_booked_by` decisions use `(id, version, content_hash)`
  snapshots and are revalidated under the lock; bare numeric selectors and
  unbooked status changes behave as specified. Added optional snapshot
  selectors to the import crate's `ExistingVoucher`/`Assignment` and
  preparation-hash bindings, and mapped them in the CLI's bank import input,
  while the legacy gate-off path refuses snapshot decisions explicitly.
- Added ledger errors `BANK_LINK_CONFLICT`, `STALE_BANK_DECISION` and
  `BANK_HUMAN_ACTION_REQUIRED` and classified them in the CLI's exhaustive
  error classifier. No user command, guide, `--help`, bundled skill or
  `CHANGELOG.md` change: the gate stays closed until R7/R8 and no CLI path
  enables it.

## How it was verified

- `cargo test -p aggountant-ledger`: full suite on the final rebased tree (224 passed, 1 ignored cost
  measurement), including the new `voucher_bank_facts` integration suite with
  the R4 required cases (two equal legs require distinct matches, two bank
  accounts, stale negative match, different booking date, absent source,
  dismissed reimport, unauthorized relink, failed batch), human dismissal /
  reinstatement, ordinary edit/restore guards, unbooked batch conflict,
  differently scaled amounts, exact retry snapshots, preview no-write, tamper
  detection, gate-off snapshot refusal, and the legacy gate-off bank tests. The
  existing randomized source-document test was extended with randomized bank
  import, snapshot binding, reimport, dismissal and reinstatement operations
  checked against the source-document oracle and the independent verifier.
- Unit tests in `voucher_journal_bank.rs` (`bank_crash_tests`) exercise crash at
  every accepted write boundary (before commit / after pending / after commit /
  after promotion) and every refusal boundary, plus booking-date gate refusals
  and observation-after-close verification.
- `cargo test -p aggountant-import` and the CLI `import_camt` integration suite
  passed on the gate-off legacy path.
- Focused review by `gpt-6-astra` (call `874c67999abe4fec8b8d314b742ea49e`,
  report `history/review-voucher-bank-facts.md`, assessment
  `history/assessment-voucher-bank-facts.{json,md}`) found nine confirmed
  defects; all fixed in `046baf9` with regression tests.
- Independent second review by `claude-opus-5-6` of the writer, verifier and
  gate parts after the first fixes (call `7434b8a577094a85a9bc61e8b44c4dd4`,
  report `history/review-voucher-bank-facts-opus.md`, assessment
  `history/assessment-voucher-bank-facts-opus.{json,md}`) found seven further
  confirmed defects; all fixed in `4e264c5` with regression tests.
- Both model-performance calls were recorded and `status` shows `logged` for
  both with receipt `2026-12-28-llm-review-voucher-bank-facts`.
- Final gate: `scripts/ci-local.sh` via the queued heavy runner on the final
  rebased tree (fmt, clippy `-D warnings`, cargo-deny, stable and Rust 1.89
  build + full workspace tests, user-guide check including site build and
  practice month).

### Crash boundaries

| Crash point | After recovery |
|---|---|
| before pre-commit pending write / before COMMIT | no pending or stale pending discarded; no bank fact, link, observation, voucher or changeset changed |
| after pending write before COMMIT | pending ahead of DB equals old checkpoint; discarded; nothing changed |
| after COMMIT before checkpoint promotion | pending equals DB and is promoted; whole batch/exception present |
| after promotion | DB and checkpoint both hold the whole change |
| refusal before rejection COMMIT | nothing changed, not even a rejection |
| refusal after rejection COMMIT before promotion | pending rejection head promoted; only the rejection was added |

## What R8 will need from the old rows

The v9 `bank_event` table has only `event_key`, `voucher_number`,
`source_fingerprint`, `projection_hash` and `recorded_at`, plus
`bank_source_observation(event_key, artifact_ref, origin, observed_at)`. It
does not store the account, booking/value dates or signed amount that the v10
immutable fact binds. R8's explicit cutover must:

- map each old `voucher_number` to the migrated `legacy-<decimal>` voucher ID
  and `legacy-<decimal>` natural-key/idempotency bindings without changing old
  voucher bytes;
- recover each event's account, booking date, value date, signed amount/currency
  and immutable statement identity from the retained statement artifact named
  by its observation, matching by event key and source fingerprint, and never
  substitute the voucher's posting date; if the artifact is absent, unreadable,
  ambiguous or its facts do not match the stored fingerprint, quarantine the
  event, list it and refuse affected changes rather than inventing facts;
- carry `source_fingerprint`, `projection_hash`, `recorded_at` and observation
  rows into `bank_event`/`bank_observation`, with `origin` preserved and
  backfilled vouchers registered so the imported-account mark comes from the
  fact account rather than a revised current body;
- commit the old heads, key aliases, bank observations and transition
  boundaries in the genesis changeset, log registrations and link bindings as
  ops, verify replay and checkpoints before commit, and refuse old binaries.

## Decisions for later review

1. **Human actor kind is the literal `"human"`.** Dismissal and reinstatement
   refuse every other actor kind (including `"agent"` and CLI default `"cli"`)
   with an audited `BANK_HUMAN_ACTION_REQUIRED`. Alternatives considered:
   richer actor roles or an explicit permission capability; the epic says
   human-only and the journal intentionally records declared, unauthenticated
   actors, so one literal keeps the rule testable without inventing auth.
2. **Schema keeps facts immutable and history in the changeset log.**
   `bank_event` and `bank_observation` are trigger-protected append-only;
   `bank_link` is the current derived projection (null voucher ID = dismissed)
   compared both ways by the verifier, like `voucher_link`. Alternative: store
   link history as append-only rows; the changeset log already retains every
   transition and a single current row avoids second-source divergence.
   `statement_identity` is the immutable event identity string, `resolution`
   records first resolution (`new_voucher`, `existing_voucher`, `backfilled`,
   `dismissed_import`); dismissal state lives in `bank_link`, not duplicated.
3. **Matching requires an unused distinct leg by account, side, currency and
   numeric amount; booking and voucher dates may differ.** Candidate search for
   amount-only matches uses `DATE_TOLERANCE_DAYS`, while reference matches and
   explicit bindings are date-independent; all candidates and contra conflicts
   are returned together with their actual evidence. Alternative: store a
   posting-index leg allocation on the link; the link table in the plan has no
   leg column, so multiplicity is computed from the voucher's legs and active
   links. Numeric comparison treats `20.0` and `20.00` equal everywhere.
4. **Dismissal voids the sole owner atomically; reinstatement can restore it
   atomically.** Reinstating to the void voucher produced by that event's own
   dismissal restores it in the same changeset; reinstating to another live
   matching voucher binds that one. Entangled owners (one voucher owning several
   active events) refuse dismissal; generic restore/void cannot reverse or
   bypass these paths. Alternative: require a new voucher instead of restoring
   the dismissed one; the epic says dismissal voids the sole owner and explicit
   reinstatement reverses it, so atomic restore is the direct reversal.
5. **Reimport never auto-rebinds and reports the current owner or dismissal.**
   Active `Existing` input naming the current owner ID reports a duplicate even
   after a revision; any booking proposed for a dismissed event reports
   `Dismissed` without changing the link; unbooked checks skip dismissed
   events. A different voucher ID still conflicts. Alternative: treat a
   dismissed event listed as unbooked as a conflict; the epic asks reimport to
   report dismissal. Accepted bindings still refuse stale snapshots under the
   lock for new bindings, and retries reconstruct recorded snapshots.
6. **Journal import request metadata lives in optional `BankBatch.change`.**
   Legacy callers leave it absent/None unchanged; gate-on homes require the
   envelope (request id, actor, principal, reason). Snapshot selectors
   (`ExistingSnapshot`, `not_booked_by_snapshots`) are refused on gate-off homes
   and numeric selectors are refused on gate-on homes. Alternative: add a new
   request type; extending the existing batch keeps one import path while no
   CLI path enables the gate yet.
7. **New errors are not in the user guide yet.** `BANK_LINK_CONFLICT`,
   `STALE_BANK_DECISION` and `BANK_HUMAN_ACTION_REQUIRED` are ledger-crate
   errors classified in the CLI dispatcher, but no user command exposes the
   journal until R7/R8; R7/R8 should document their user-facing catalogue/messages.
8. **Verifier independence.** `journal_verifier_bank.rs` duplicates SQL reads,
   replay and matching logic, sharing only the strict V2 wire decoder (as R2
   does); `journal_verifier.rs` only dispatches the bank replay and compares
   idempotency aliases. This keeps the bank proof independent of writer helpers.

## Acceptance criteria

- [x] The bank rules in "Storage and proof", "Reference contract" and "Write and command behavior", and the R4 row's required tests, hold, each with a test.
- [x] Every event has exactly one live owner with its own matching leg, or is explicitly dismissed; the independent verifier proves it from the log.
- [x] Importing the same statement again changes nothing and reports the current owner or the dismissal.
- [x] With the gate off nothing changes.

## Failed or incomplete tool/review steps

None. Both required external reviews returned complete, both model-performance
records verified on `status`, and no required step was skipped.
