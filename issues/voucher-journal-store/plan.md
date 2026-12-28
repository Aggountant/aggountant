# Plan — voucher journal store (R2)

This is the implementation plan for slice R2 of `issues/editable-vouchers`. It fixes
the details the epic leaves to the store: the exact schema, the writer's ordering
and crash boundaries, the activation gate, the verifier's independent replay and
the checkpoint protocol. Slice R2 builds create, revise, void and restore only;
number assignment (R3), bank facts (R4), process references (R5), consumers (R6),
user commands (R7) and real-home migration (R8) are left as named seams.

## Activation gate

The gate is an explicit value on the library opening path, not an environment
variable (the ledger integration tests share one process and must not mutate
process-wide state):

```rust
pub enum EditableVouchersGate { Disabled, Enabled }
Ledger::init_with_gate(home, gate)
Ledger::open_with_gate(home, gate)
```

`Disabled` is what `Ledger::init`, `Ledger::open` and every existing CLI path use:
the database is schema v9, byte-for-byte the old format, and a previous binary
opens it. `Enabled` initializes a fresh synthetic home directly at the journal
schema (`PRAGMA user_version = 10`) and opens only a v10 store. Opening a v9 home
with the gate enabled refuses instead of converting it; opening a v10 home with
the gate disabled is refused as a newer store. Real homes are still migrated only
by R8's explicit, backed-up cutover.

All new code lives in `crates/ledger/src/store/voucher_journal.rs` and the
independent verifier in `crates/ledger/src/store/journal_verifier.rs`.
`sqlite_fiscal.rs` changes only where a read or an opening path is shared: the
store carries a `Legacy`/`Journal` flavour, journal reads load the live image
through the new module, and `Ledger::snapshot`/`verified_snapshot`/`verify`
dispatch to the journal verifier.

## Exact schema (v10)

Tables:

- `chain_head(series TEXT PRIMARY KEY, head_hash BLOB NOT NULL, head_seq INTEGER NOT NULL CHECK(head_seq >= 0))`
  — one `main` row, seeded with the zero hash at content sequence 0. It names the
  **content** chain only; the old `counter` and voucher-number chain head are gone.
- `voucher_content(seq INTEGER PRIMARY KEY CHECK(seq >= 1), id TEXT NOT NULL, prev_hash BLOB NOT NULL, hash BLOB NOT NULL UNIQUE, canonical_bytes BLOB NOT NULL, chart_version TEXT NOT NULL, sealed_at TEXT NOT NULL, actor TEXT NOT NULL, natural_key TEXT NOT NULL, request_hash TEXT NOT NULL, source_fingerprint TEXT, policy_set TEXT NOT NULL, software_version TEXT NOT NULL, sent_hash TEXT, cs INTEGER NOT NULL, UNIQUE(seq, id), FOREIGN KEY(cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED)`
  — append-only content versions. `hash = SHA256(prev_hash || canonical_bytes)`
  is the existing `wire::chain_hash`; `prev_hash` is the previous content row's
  hash (zero for the first). `cs` is the changeset that appended it.
- `changeset(seq INTEGER PRIMARY KEY CHECK(seq >= 1), request_id TEXT NOT NULL UNIQUE, header BLOB NOT NULL, prev_hash BLOB NOT NULL, hash BLOB NOT NULL UNIQUE)`
  — append-only changeset chain. `hash` is the framed domain-separated digest
  defined below.
- `changeset_op(cs INTEGER NOT NULL, idx INTEGER NOT NULL CHECK(idx >= 0), kind TEXT NOT NULL, id TEXT, payload BLOB NOT NULL, PRIMARY KEY(cs, idx), FOREIGN KEY(cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED)`
  — ordered operations; index `changeset_op_by_id(id)` for history by ID. A unique
  partial index on `(cs, id) WHERE id IS NOT NULL` enforces at most one state
  change per affected ID per changeset.
- `voucher_registry(id TEXT PRIMARY KEY, final_no INTEGER UNIQUE CHECK(final_no IS NULL OR final_no >= 1), state TEXT NOT NULL CHECK(state IN ('live','void')), version INTEGER NOT NULL CHECK(version >= 1), content_seq INTEGER NOT NULL, created_cs INTEGER NOT NULL, created_idx INTEGER NOT NULL, last_cs INTEGER NOT NULL, origin_cs INTEGER NOT NULL, producer TEXT NOT NULL, UNIQUE(content_seq, id), FOREIGN KEY(content_seq, id) REFERENCES voucher_content(seq, id) DEFERRABLE INITIALLY DEFERRED, FOREIGN KEY(created_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED, FOREIGN KEY(last_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED, FOREIGN KEY(origin_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED)`
  — current voucher state, with composite ownership to content.
  `final_no` exists and is UNIQUE but R2 never sets it (R3's seam); index
  `voucher_registry_max_final_no(final_no)` supports the later max query.
- `voucher_link(correcting_id TEXT PRIMARY KEY, target_id TEXT NOT NULL, target_version INTEGER NOT NULL, target_hash BLOB NOT NULL, origin_cs INTEGER NOT NULL, FOREIGN KEY(correcting_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED, FOREIGN KEY(target_id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED, FOREIGN KEY(origin_cs) REFERENCES changeset(seq) DEFERRABLE INITIALLY DEFERRED)`
  — the current correction link derived from the voucher's current body, kept as a
  derived table for the target guard and independently recomputed by the verifier.
  This is the R2 meaning of the epic's "links"; bank links arrive with R4.
- `idempotency(natural_key TEXT PRIMARY KEY, id TEXT NOT NULL, original_request_hash TEXT NOT NULL, FOREIGN KEY(id) REFERENCES voucher_registry(id) DEFERRABLE INITIALLY DEFERRED)`
  — every natural-key alias and its original binding, never removed on void.
- `rejections(...)` — the existing hash-chained rejection table (same columns and
  `rejection_hash`), append-only.
- `period`, `period_transition`, `fiscal_year`, `fiscal_year_transition`,
  `fiscal_year_definition`, `fiscal_year_asset_register`, `adjustment_attribution`
  — unchanged copies of v9 so period gates, calendar reads and reports share the
  same read paths. R3/R5 extend their transitions to record changeset boundaries.
- No `vouchers` table, no `counter`. The store's read module derives the live
  view directly by joining `voucher_registry` (`state='live'`) to
  `voucher_content(content_seq)`. R2's compatibility projection for existing
  reports is described under "Gate-on reads".

Triggers (SQLite `BEFORE` triggers, all `RAISE(ABORT)`):

- `voucher_content`: reject UPDATE/DELETE; on INSERT require
  `NEW.seq = COALESCE(MAX(seq),0)+1` and `NEW.prev_hash` equal to the previous
  content hash (or the zero hash for seq 1).
- `changeset`: reject UPDATE/DELETE; on INSERT require contiguous `seq` and
  `prev_hash` equal to the previous changeset hash (or zero for seq 1).
- `changeset_op`: reject UPDATE/DELETE; on INSERT require contiguous `idx` within
  its `cs` starting at 0.
- `voucher_registry`: reject DELETE; reject UPDATE that changes `id`,
  `created_cs`, `created_idx`, `producer`, or that changes/clears a non-null
  `final_no`.
- `voucher_link`: reject UPDATE/DELETE? No — it is a derived projection updated
  by the changeset writer; FKs already reject dangling IDs. It is compared by the
  verifier, and only the writer transaction touches it.
- `chain_head`: reject DELETE; reject an UPDATE that moves `head_seq` by anything
  other than 0, or that disagrees with the content row at `head_seq` (zero,
  head_seq 0).
- `idempotency`: reject UPDATE/DELETE (aliases and original bindings persist).
- `rejections`: reject UPDATE/DELETE (append-only).

Foreign keys are enabled on every runtime connection; all forward references to
the changeset being written are `DEFERRABLE INITIALLY DEFERRED`, so SQLite checks
them at COMMIT while the writer still writes operations before the changeset row.

## Canonical framing and hashes

All payloads and headers are canonical JSON objects with
`"format_version": 1`, encoded with the project's JCS canonical encoder (strings
and integers only). Byte-string hashing uses a local framing function:

```
frame(tag, parts) = SHA256( len_u64_be(tag) || tag
                          || for each part: len_u64_be(part) || part )
```

- Operation digest: `frame("aggountant-journal-op-v1", [kind, id_presence("0"|"1"), id_or_empty, canonical_payload])`.
- Changeset hash: `frame("aggountant-journal-changeset-v1", [prev_hash_bytes, seq_u64_be, canonical_header, op_count_u64_be, op_digest_0, ...])`.

The header binds: format version, changeset kind, request ID, intent digest (the
hash of the original intent excluding the request ID: operation kind, actor,
principal, reason, targets, base versions and intended content/fields), actor
kind and ID (declared, not authenticated), principal, reason, commit time,
software version, the rejection-log head `(seq, hash)` and the period, year and
attribution log heads `(count, hash)` as read in the writer lock. The intent
digest is also what `idempotency.original_request_hash` stores.

The op payloads bind all state needed for the verifier to replay without the
writer's frames: content sequence/prev_hash/hash and outside-body provenance for
create/revise, before and after registry state (version, content_seq, content
hash, state), created/result version, `origin_cs`/`last_cs`, producer on create,
the ordered natural keys on create, and the correction link before/after with
its target `(id, version, content_hash)`.

## Writer

One `BEGIN IMMEDIATE` transaction inside the store mutex:

1. Validate request metadata (request ID, actor, principal, non-blank reason).
2. Look up `changeset.request_id`. Same request ID + same intent digest returns
   the recorded result reconstructed from that changeset's op payloads with
   `replayed=true`. Same request ID + different digest is refused
   (`IDEMPOTENCY_KEY_REUSE`) and logged as a rejection only.
3. Open a savepoint. Create also checks natural keys: an existing key bound to
   the same original intent digest replays the recorded create result; an
   existing key bound to anything else is refused and logged. Refused requests
   are not changesets, so a refused request ID may be submitted again later.
4. Resolve and validate inside the lock:
   - registry/content lookup and exact base version for revise/void/restore;
   - create: generate an unused `VoucherId` (against the registry), build the
     numberless `VoucherBodyV2` with the active chart version and the content
     chain head, append to the content chain;
   - revise: same ID, append a new V2 body version on the content chain, update
     the registry CAS on `(id, version, state='live', content_seq)`;
   - void: state live -> void, increment version, no content; refuse if any live
     correction names this voucher as target (`CORRECTION_TARGET_PROTECTED`,
     citing the dependent ID);
   - restore: state void -> live, increment version, no content; require the
     latest operation on this ID to be a standalone `voucher.void`, and revalidate
     a structured correction target;
   - correction targets on create/revise/restore must currently be live with the
     exact `(version, content_hash)` of the snapshot (`STALE_CORRECTION_TARGET`
     otherwise);
   - the period/fiscal-year gate (`posting_gate_refusal`) is evaluated for both
     the old posting/VAT period (revise, void, restore) and the new one (create,
     revise), without a ClosingAuthority in R2; a refusal is logged. Storage
     failures (`Store`, CAS, chain corruption and related infrastructure
     errors) always roll back without appending a rejection, even when they
     surface through a validation or correction-target lookup;
   - producer, keys, reason and actor are validated as non-empty tokens.
5. Compute the changeset seq (contiguous), operation payload/digest, header and
   changeset hash. Insert content/registry/idempotency/link changes and
   `changeset_op` rows; insert the `changeset` row last. The registry CAS and
   unique constraints turn any logic bug into a loud failure.
6. Before COMMIT write the new checkpoint (`changeset head/seq` and `rejection
   head/seq`) to `<fiscal.sqlite>.journal-checkpoint.pending` atomically
   (temp-file + fsync + rename + directory fsync). If that fails, roll back.
7. COMMIT. Then atomically write and fsync
   `<fiscal.sqlite>.journal-checkpoint` from the durable pending file and only
   afterwards remove the pending file. Directory fsync failures propagate; a
   failed promotion leaves the pending file recoverable, and every writer
   recovers any pending publication before opening a new transaction so it can
   never overwrite an earlier acknowledged write's recovery record. A sidecar
   advisory lock (`<fiscal.sqlite>.journal-lock`) is held across recovery,
   COMMIT and promotion by writers, and by opening/verifying readers, because
   SQLite's own lock ends at COMMIT while checkpoint publication continues.
   A missing pending file at promotion is an error. A fresh open that finds no
   database schema but an existing checkpoint or pending file fails closed
   instead of overwriting the trusted checkpoint with a new empty store.

Domain refusal path: roll back to the savepoint (nothing but the rejection log
changes), append one hash-chained rejection record with the intent digest, reason
code, actor, target and note, write the pending checkpoint with the new rejection
head, COMMIT and promote. Storage errors roll back and leave no pending change.
An ambiguous commit is resolved by retrying the same request ID: the recorded
changeset either exists and replays, or does not and can be attempted again.

Crash at each boundary:

| Crash point | After recovery |
|---|---|
| before pending write, or before COMMIT | no pending or pending discarded because DB equals the old checkpoint; nothing changed |
| after pending write, before COMMIT | pending is ahead of the DB while the DB equals the old checkpoint; pending is discarded; nothing changed |
| after COMMIT, before rename | pending equals the DB; pending is promoted to checkpoint; the whole change is present |
| after rename | checkpoint and DB both hold the whole change |
| refusal before rejection COMMIT | no change, not even a rejection |
| refusal after rejection COMMIT before rename | pending has the new rejection head and is promoted; only the rejection was added |

Recovery runs on gate-on open and before checkpoint comparison: a pending file
matching the DB is promoted; a pending file ahead of a DB that still matches the
trusted checkpoint is discarded; any other disagreement fails closed.

## Checkpoints

The checkpoint file is outside SQLite, next to the store:

```json
{"format_version":1,"changeset_seq":N,"changeset_head":"<hex>",
 "rejection_seq":M,"rejection_head":"<hex>"}
```

Zero heads use the zero hash. The verifier compares the trusted checkpoint with
the DB: a DB changeset or rejection sequence below the checkpoint, or a head that
is not the checkpoint head at that sequence, is reported as a truncated log.
Internal consistency alone cannot catch a truncated tail; the checkpoint can.

## Independent verifier

`journal_verifier.rs` reads the SQLite rows itself, uses its own framing/canonical
helpers and its own replay state machine (it does not call the writer's apply or
decode helpers and shares no replay function with it). It proves:

1. **Content chain**: contiguous `voucher_content` seq 1..head, each `prev_hash`
   chains to the previous hash, `hash` recomputes over the stored canonical bytes,
   the body strict-decodes as `VoucherBodyV2` with owner ID equal to `id`, and
   `chain_head` matches the last row. Every content row was appended by exactly
   one create/revise op (an unreferenced extra row is an orphan).
2. **Changeset chain**: contiguous `changeset` seq 1..N, `prev_hash` chains,
   every `header` parses as format version 1 and its hash recomputes from the
   ordered `changeset_op` rows as they exist; per-changeset `idx` is contiguous
   from 0; every header's bound rejection/period/year/attribution heads are valid
   existing heads and non-decreasing across changesets. A removed operation
   changes the recomputed changeset hash; a changed header changes its hash.
3. **Replay in operation order**: maintain expected maps for registry, idempotency
   keys and correction links. Check every operation's kind, target ID, base
   version, before content pointer/hash/state, content row identity/provenance
   (including actor, request digest, software version and natural-key binding
   against the header, create keys and previous content, not merely against a
   matching payload), result version/state/origin/last changeset, producer
   immutability, unique natural keys, correction target liveness/exact snapshot,
   target-protection guard on revise/void/restore, standalone-void restore rule,
   and content chain append continuity. Create expects `final_no` null; R2 has
   no assignment operation, so a number in a create row or payload is rejected.
   Reject unknown op kinds, self-links, stale targets or a replayed state/set
   transition that the rules forbid.
4. **Exact derived-state equality**: compare the replay's registry, idempotency
   and link maps against the stored tables both ways (every column), so tampered
   metadata, a wrong `content_seq` pointer, a missing/extra registry row, key or
   link is reported. Every registry `(content_seq, id)` points at its content
   row and every stored content row is claimed by an operation.
5. **Rejection chain**: recompute every rejection hash and `prev_reject_hash`,
   check contiguous seq. The checkpoint anchors its head.
6. **Existing period/year/attribution chains**: recompute and fold the
   unchanged v9 period-transition, fiscal-year-transition and attribution logs
   against their materialized rows, so the journal branch does not lose the
   legacy `verify` checks; header-bound log heads must name verified rows.
7. **Checkpoint**: resolve pending publication as above, then report truncation
   whenever the DB is behind or diverges from the trusted checkpoint.

The verifier returns a `JournalVerifyReport` (counts and heads). `Ledger::verify`
on a gate-on home maps success into the existing `VerifyReport` and failure into
`HASH_CHAIN_BROKEN`, so every existing integrity assertion refuses a tampered
journal. `Ledger::verify_journal` returns the detailed report.

## Gate-on reads and the report bridge

The new live/history reads never expose a provisional number:

- `JournalVoucherView`: full ID, version, state (`live`/`void`), `final_number`
  (`None` in R2), content sequence/hash, current body as `VoucherBodyV2`, producer,
  created/last changesets, correction target snapshot if any, and whether a
  structured link exists.
- `journal_history(id)`: the voucher's contents and state changes in changeset
  order (version, content hash, state, changeset seq/hash, reason/time/actor).
- `list_live_vouchers` / `list_journal_history`: live view and full history
  including tombstones, by ID.

Existing reports (`monthly_statements_report`, `export_journal`, VAT preview,
year statements, period/year voucher lists) call `verified_snapshot()`. On a
gate-on home that reads the live registry joined to `voucher_content`, runs the
independent verifier in the same SQLite snapshot, and builds the existing
`BookSnapshot` value from the live V2 bodies. This is a compatibility bridge for
R2 only: V2 fields are projected into an in-memory `VoucherBody` with a
deterministic 1-based live ordinal so unchanged report code can fold the figures.
The ordinal is not persisted, not returned by journal reads, never written into
a changeset and never called a final number; R6 replaces the report/consumer
projections with IDs and confirmed numbers. Because existing report code cannot
yet carry a structured `corrects` snapshot in its legacy body projection, the
bridge drops that link field from the projected legacy body (the journal body and
verifier keep it).

## Decisions where the epic needed a smallest reading

1. **Gate is a library opening parameter** (`EditableVouchersGate`), not an
   environment variable or Cargo feature: tests share a process, existing CLI
   paths stay gate-off without edits, and a gate-on home is explicitly a new
   synthetic v10 store. The intent digest covers caller-supplied intent, actor,
   reason, bases and ids, not the chart version resolved from current
   masterdata, so an unchanged retry still replays after chart activation; the
   accepted content still binds the chart version it was written under.
2. **Schema v10 is a fresh-store format, not a v9 migration** in R2. R8 owns the
   explicit cutover from v9 to v10; gate-on open refuses v9 rather than converting.
3. **Correction links are a derived `voucher_link` table** in R2; the epic names
   `bank_link` for R4. Verifier recomputes correction links from op payloads.
4. **R2 writes only voucher create/revise/void/restore**. Close numbering,
   bank facts, process references, period/year transition changeset boundaries
   and consumer changes remain for their slices; the schema keeps `final_no` and
   the period/year/attribution tables ready for them.
5. **Gated report/export bridge carries the stable ID, not a shifting ordinal.**
   Existing report and export structs keep their legacy numeric field for
   gate-off homes, but on a gate-on home the bridge sets `voucher_id` to the
   stable journal ID, sets the numeric field to 0, and renders/prints the ID
   instead of a `#n` number or hledger `voucher:n` code. For the remaining
   consumer projections that still take a legacy `VoucherBody` number
   (year statements, VAT lists, close content), the bridge uses the voucher's
   permanent creation rank among every voucher ever created, including void
   tombstones, so voiding or restoring one voucher never moves another's
   reference. R6 replaces those surfaces with IDs; the plan does not claim a
   creation rank is a final number.
6. **Refused requests are not changesets**; only accepted writes form the
   changeset chain. A refused request ID can be retried if state changes, while
   an accepted request ID replay always returns the recorded result.
