# Result: voucher-journal-store

## What changed

- Added the gated editable-voucher journal store in
  `crates/ledger/src/store/voucher_journal.rs` beside `sqlite_fiscal.rs`
  (schema v10, only through `EditableVouchersGate::Enabled`). It adds
  `voucher_content` (append-only canonical V2 bodies + provenance + content
  chain), `voucher_registry` (state, version, content pointer, creation
  coordinates, producer, nullable unique `final_no`), `changeset` /
  `changeset_op`, `voucher_link` (correction-target projection), checkpointed
  `idempotency` aliases and append-only `rejections`, with SQLite triggers
  guarding append-only rows, contiguous chains, immutable registry columns and
  chain-head agreement and deferred FKs to the final changeset.
- Implemented one atomic writer (`apply_change`) for create, revise, void and
  restore through `Ledger::create_voucher` / `revise_voucher` / `void_voucher` /
  `restore_voucher`: request-ID retry/reuse, natural-key aliases and original
  binding, CAS base versions, correction target exact snapshot and target
  protection, standalone-void restore, version increments, period/fiscal-year
  gates, creation-only VAT corrections, savepoint refusal rollback with
  rejection-only logging, and storage errors that roll back without rejection.
- Implemented checkpoint publication outside SQLite:
  `<fiscal.sqlite>.journal-checkpoint` plus durable
  `.journal-checkpoint.pending`, temp-file + fsync + rename + directory fsync,
  a sidecar advisory lock `<fiscal.sqlite>.journal-lock` across recovery,
  commit and promotion (and opening/verified readers), recovery of pending
  publication before every write and on open, and fail-closed treatment of a
  missing database over an existing checkpoint.
- Added the independent verifier in
  `crates/ledger/src/store/journal_verifier.rs`: its own SQL reads, canonical
  JSON and framing/hash code and its own replay state machine (no writer replay
  helpers). It verifies content/changeset chains, canonical V2 bodies, exact
  content ownership and no orphan rows, header/op digests, natural keys,
  correction links, provenance against header/request/previous content,
  `final_no: null`, rejection chain, existing period/fiscal-year/attribution
  chains, historical posting/VAT gates against header-bound verified prefixes
  and checkpoint truncation. `Ledger::verify_journal` returns the detailed
  report; `Ledger::verify`/`verified_snapshot` dispatch to it on gate-on homes.
- Added live/history reads (`journal_voucher`, `list_journal_live`,
  `list_journal_history`, `journal_history`) and the gate-opening API
  `Ledger::init_with_gate` / `open_with_gate` / `journal_enabled`.
- Kept gate-off homes on schema v9 with the old tables, bytes, migrations and
  previous-binary compatibility. Unmigrated legacy mutation paths (legacy seal,
  period/year transitions, attribution, bank batch) refuse with
  `JOURNAL_NOT_ENABLED` on a journal home instead of writing past the changeset
  log/checkpoint; shared `record_rejection` became checkpoint-aware.
- Added `voucher_id` to journal export/report rows (`JournalTransaction`,
  `ReportVoucherSource`, `ReportSourceRef::SealedVoucher`; serde skips it when
  absent so gate-off output bytes are unchanged), set the legacy numeric field
  to 0 there, and made hledger/HTML render the stable ID instead of a provisional
  `#n` / `voucher:n`. For remaining legacy-number consumers (year statements,
  VAT lists, close content), the bridge uses each voucher's permanent creation
  rank among all registry rows including void tombstones, so void/restore never
  moves another voucher's reference.
- Added focused ledger error variants and codes (`JOURNAL_NOT_ENABLED`,
  `INVALID_CHANGE_REQUEST`, `STALE_BASE_VERSION`, `VOUCHER_STATE_CONFLICT`,
  `STALE_CORRECTION_TARGET`, `CORRECTION_TARGET_PROTECTED`) and classified them
  in the CLI error classifier. No new user command, `--help`, guide, skill or
  `CHANGELOG.md` change: the gate is closed until R8 and no CLI path enables it.

## How it was verified

- `cargo test -p aggountant-ledger`: full ledger unit and integration suite,
  including the unchanged legacy tests and the new
  `crates/ledger/tests/it/voucher_journal.rs` suite (gate-on create/revise/
  void/restore/history, live reports/export, exact retry vs ID reuse, stale
  base, stale correction target, target protection, refusal-only rejection
  change, tampered metadata/pointer/missing op/orphan content/truncated log,
  stable-ID export/report, stable creation rank, gate-off v9 refusal, legacy
  mutation refusal, randomized source-document model sequence) and unit tests
  (`journal_crash_tests`: crash at every accepted/refusal write boundary and
  pending discard; `review_fix_tests`: checkpoint recovery ordering, blank
  metadata, missing database with checkpoint, sidecar lock serialization,
  missing pending promotion, storage failure rollback, blank header fields,
  VAT-correction creation-only, period-chain tamper, chart-independent intent
  digest, storage-error rollback).
- `scripts/ci-local.sh` passed on the final tree after rebasing onto the
  `feature/voucher-model` tip `360c829` (fmt, clippy `-D warnings`, cargo-deny,
  stable and Rust 1.89 build + full workspace tests, user-guide check including
  site build and practice month). The rebase resolved only a test merge in
  `monthly_reports.rs`; the reviewed writer and verifier code is unchanged.
- Reviews:
  - Focused `/llm-review` by `gpt-6-astra` (call
    `e6ec6b2e9e2e4bfdbb03494847a1ffb9`, receipt
    `2026-12-28-llm-review-voucher-journal-store-r2`) found seven confirmed
    defects (checkpoint recovery overwrite, directory fsync errors, legacy
    rejection checkpoint poison, missing period/year verification, VAT-correction
    mutation exception, chart-dependent retry digest, escaped live ordinals);
    all fixed in `ff2ec25` (originally `6de2d7a`), recorded in `review.md` /
    `assessment.md`/`.json`.
  - Independent second `/llm-review` by `claude-opus-5-6` of the writer and
    verifier (call `9bb6d97c2a7c4c71846f5583920c5b34`, receipt
    `2026-12-28-llm-review-voucher-journal-store-r2-opus`) found six confirmed
    defects (blank principal mismatch, missing-database checkpoint overwrite,
    checkpoint recovery/promotion race, shifting ordinals in remaining
    consumers, storage errors logged as refusals, verifier trusting
    payload-asserted provenance/`final_no`); all addressed in `f48b967`
    (originally `e1d6e1c`) with regression tests, recorded in `review-opus.md` /
    `assessment-opus.md`/`.json`.
- Both model-performance calls were recorded and `status` shows `logged` with
  their receipts; no failed or incomplete review call.

### Cost measured on normal postings

Debug build (`cargo test` profile), same synthetic home and 2-posting draft, one
create/seal per voucher; host is shared and timings are noisy. Legacy seal is
`Ledger::seal` on a gate-off v9 home; journal create is
`Ledger::create_voucher` through the gated v10 writer (including changeset
framing, content chain, registry/idempotency writes and checkpoint
publication). `verify_journal` is the independent verifier over the finished
home; legacy verify is `Ledger::verify` on the v9 home.

| Vouchers | Path | Total writing | Per posting | Full verify |
|---|---|---|---|---|
| 1 000 | legacy seal | 2 362 ms | 2.4 ms | 73 ms |
| 1 000 | journal create | 13 162 ms | 13.2 ms | 725 ms |
| 4 000 | legacy seal | 13 339 ms | 3.3 ms | 327 ms |
| 4 000 | journal create | 80 524 ms | 20.1 ms | 2 843 ms |

The added cost is dominated by the durable checkpoint publication (temp file
fsync + rename + directory fsync + promotion) and the sidecar lock per posting,
not by changeset framing or the verifier; the verifier is a linear walk
(0.7 s at 1 000 and 2.8 s at 4 000 in debug) and is not run on every posting.
Reproducible with
`cargo test -p aggountant-ledger --test it voucher_journal::measure_posting_cost -- --ignored --nocapture`.

## Decisions for later review

1. **Gate is a library opening parameter (`EditableVouchersGate`)**, not an
   environment variable or Cargo feature: tests share one process, all existing
   CLI paths stay gate-off without edits, and a gate-on home is a fresh
   synthetic v10 store. Opening a v9 home with the gate enabled refuses with
   `STORE_MIGRATION_REQUIRED`; gate-off open refuses v10 as newer.
2. **Schema v10 is a fresh-store format in R2, not a v9 migration.** R8 owns the
   explicit backed-up cutover. The schema keeps `final_no` (nullable unique,
   never set here) and unchanged v9 period/year/attribution tables ready for
   R3/R5.
3. **R2 writes only voucher create/revise/void/restore.** Number assignment
   (R3), bank facts (R4), process references (R5), consumer format versioning
   (R6), user commands (R7) and real-home migration (R8) are left as seams.
   Unmigrated legacy mutation paths refuse on a journal home rather than
   writing without a changeset boundary or checkpoint update.
4. **Checkpoint protocol uses a sidecar advisory lock** held across recovery,
   commit and promotion (and verified reads). This serializes journal
   operations even when the gate-on store is used from independent
   connections; the new-home `.gitignore` excludes
   `/fiscal.sqlite.journal-*`. Lift/restore of a missing database with an
   existing checkpoint fails closed instead of reinitializing over it.
5. **Correction links are a derived `voucher_link` table in R2** (the epic's
   `bank_link` is R4). The writer uses it for target protection; the verifier
   recomputes links from op payloads and compares both ways.
6. **Intent digest excludes the chart version resolved from current
   masterdata**, so an unchanged retry replays after chart activation; accepted
   content and provenance still bind the chart version written. The digest
   covers kind, actor, principal, reason, target/base versions, draft, keys,
   producer and policy.
7. **Natural-key replay after void reports the voucher's current void state**
   (keeping the original create changeset) while an exact request-ID retry
   returns the originally recorded result. Refused requests are not changesets,
   so a refused request ID can be re-evaluated later.
8. **VAT-period corrections are creation-only** (`corrects_vat_period`); revise,
   void and restore refuse existing or newly introduced VAT-period corrections,
   and the verifier replays that guard. Structured correction targets keep
   their separate liveness/exact-snapshot rules.
9. **Storage vs domain refusal classification is centralised**: `Store`, CAS,
   chain/corruption, audit/backup and migration errors roll back with no
   rejection; domain refusals roll back to the savepoint and append only a
   rejection record (plus checkpoint publication).
10. **Report bridge**: journal export/report rows carry stable `voucher_id` and
    render it instead of a provisional number; remaining legacy-number
    consumers use a permanent creation rank including void tombstones, so no
    reference shifts. R6 replaces those surfaces with ID-aware formats; the
    creation rank is not a final number and is never stored as one.
11. **Verifier independence**: it duplicates SQL reads, framing/hash and replay
    logic instead of calling the writer, while reusing the trusted wire V2
    strict decoder and the existing period/year/attribution hash definitions.
    It also verifies those legacy chains and replays historical posting/VAT
    gates against header-bound verified prefixes.
12. **New error codes were not added to the user-guide error table** because no
    user command exposes the gate in R2; the CLI error-classification match was
    extended only to keep the workspace exhaustive. R7/R8 should document the
    user-facing codes with the commands.

## What was not done or not covered

- No R3-R8 work: no final number assignment at close, bank facts, process
  references, ID-aware format versioning for all consumer outputs, user
  commands, or real-home migration/cutover. No real or legacy home is converted
  by this build.
- The previous binary itself was not executed against a new gate-off home; the
  gate-off schema/migrations/DDL and legacy read/write tests are unchanged and
  the new schema only activates through `EditableVouchersGate::Enabled`.
- No user-guide, `--help`, bundled-skill or `CHANGELOG.md` change: no user
  command or CLI surface enables the gate.
- `JournalTransaction` and `ReportVoucherSource` gained an optional
  `voucher_id` field (omitted from serialization when `None`); gate-off serialized
  output and hledger rendering stay byte-compatible.
- The cost table is from a debug build on a shared machine, not a release
  benchmark; the host noise means absolute milliseconds vary between runs, but
  the journal writer's per-posting checkpoint cost is the visible difference.

## Acceptance criteria

- [x] With the gate off, every existing test passes unchanged and a home written by this build is readable by the previous one.
- [x] With the gate on, a new synthetic home can create, revise, void and restore vouchers through the one writer, and every existing report reads the live state.
- [x] The verifier recomputes the registry, keys and links from the change log with code of its own, and reports tampered metadata, a wrong content pointer, a missing operation, an orphan content row and a truncated log (against a checkpoint).
- [x] An exact retry returns the recorded result; the same request ID with another intent, a stale base version and a stale correction target are refused, and a refusal changes nothing except the rejection log.
- [x] A crash at every write boundary leaves either the whole change or nothing.
- [x] The cost of the added checks on a normal posting is measured on 1 000 and 4 000 vouchers and recorded.

## Failed or incomplete tool/review steps

None. Both required external reviews returned complete, both model-performance
records verified on `status`, and no required step was skipped.
