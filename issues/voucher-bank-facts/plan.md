# Plan — voucher bank facts (R4)

This is the implementation plan for slice R4 of `issues/editable-vouchers`. It
realizes the epic's bank rules on the gated editable-voucher journal (schema
v10), leaving the legacy v9 bank import (gate off) byte-for-byte compatible.
Bank facts, links and observations live in their own module
(`crates/ledger/src/store/voucher_journal_bank.rs`) declared inside
`voucher_journal.rs`, so the shared journal file gains only schema/application
dispatch. The independent bank verifier lives in
`crates/ledger/src/store/journal_verifier_bank.rs`, called from
`journal_verifier.rs` through one dispatch point and sharing no replay helper
with the writer. No CLI path enables the gate and no new user command appears.

## Storage (added to the fresh v10 schema)

All tables carry the same `changeset` boundary as the R2 journal tables,
foreign keys to `voucher_registry(id)` (historical/void owners included) and
`changeset(seq)` are deferred to commit, and the writer is the only code that
mutates the derived current link.

- `bank_event(event_key PK, statement_identity, bank_ref, source_fingerprint,
  account, booking_date, value_date NULL, signed_amount, currency,
  projection_hash, resolution, created_cs, created_idx)` — immutable statement
  fact. `statement_identity` is the bank's account-scoped entry reference
  frozen on first observation; `signed_amount` is canonical decimal text with
  the side sign (positive money in, negative money out); `resolution` records
  the immutable first resolution kind (`new_voucher`, `existing_voucher`,
  `backfilled`, `dismissed_import`). Triggers reject UPDATE/DELETE.
- `bank_link(event_key PK, voucher_id NULL, origin_cs)` — current booking;
  `voucher_id IS NULL` with the link row present is an explicit human
  dismissal. The row is a derived projection of the changeset log; the
  verifier compares it both ways. A delete is rejected by trigger.
- `bank_observation(event_key, artifact_ref, origin, observed_at, cs)` —
  retained statement sightings; `PRIMARY KEY(event_key, artifact_ref)`,
  `origin IN ('import','backfill')`, append-only triggers. A statement file
  contributes at most one observation per event.
- The R2 triggers for content/changeset/op indices apply unchanged; the
  `changeset_op` unique partial index on `(cs,id)` enforces one state change
  per affected ID in a set. Indexes on `bank_link(voucher_id)`,
  `bank_observation(artifact_ref)` and `bank_event(event_key)` support reads.

Old v9 tables are untouched while the gate is off. R8 will need, from each old
`bank_event` row: the legacy voucher number (mapped to `legacy-<decimal>`), the
source fingerprint, projection hash and recorded time, and recovery of the
immutable account/booking/value dates/signed amount from the retained statement
artifact by event key and fingerprint (never from the voucher's posting date);
old `bank_source_observation` rows become `bank_observation`, and missing or
ambiguous recovered facts are quarantined and block affected changes.

## Operations added to the changeset log

Every op payload is canonical JSON with `format_version: 1`; the op `id` is the
affected event key (`bank.*`) or voucher ID (`voucher.*`). `intent_digest` is
the SHA-256 of canonical JSON of the caller intent (action, actor, principal,
reason, base snapshots, artifact, entries/drafts/facts), never of wall-clock
observed time or resolved chart version.

1. `voucher.create` (reused R2 op) — one per new voucher sealed by a statement
   import, with natural key = event key, producer `bank-import`, source
   fingerprint = statement fingerprint, and the statement as attachment.
2. `bank.record` (id = event key) — creates the immutable first fact if absent
   (payload `before_fact` null / `after_fact` fact), adds a new observation
   (`observation_added`), sets `bank_link` to the owner (`link_before` /
   `link_after`), and where binding an outside voucher adds the event key's
   `idempotency` alias (`idempotency_added`). Payload also names the entry
   outcome and the owner snapshot `(id, version, content_hash)` so an exact
   request replay reconstructs the recorded result. A duplicate sighting in a
   new artifact is this op with facts/link unchanged and one observation.
3. `bank.dismiss` (id = event key) — human-only (`actor.kind == "human"`),
   nonblank reason in the header. Requires the current link owner's exact
   `(id, version, content_hash)` snapshot; refuses entangled owners (any other
   active event linked to the same voucher), protected correction targets and
   VAT corrections. The same changeset carries `voucher.void` for that sole
   owner and updates `bank_link.voucher_id` to null with `origin_cs`.
4. `bank.reinstate` (id = event key) — human-only, nonblank reason, and a
   simultaneous exact-snapshot binding. If the target is live, the changeset
   binds the link after validating the leg; if it is the void voucher produced
   by this event's own dismissal, the same changeset carries
   `voucher.restore` and then binds the live result. A dismissed event is never
   rebound by a statement import.
5. Ordinary `voucher.revise` / `voucher.void` from R2 are validated by the
   independent bank replay: a revision of an active owner must keep a matching
   distinct leg for every event linked to it; a void must be accompanied in the
   same changeset by the `bank.dismiss` of every active event linked to it.

Matching uses the account, side, currency and amount of a voucher's posting
legs (`booking and voucher dates may differ`); each active event consumes one
distinct matching leg, so two equal events need two equal legs. Candidate
search still flags a manual voucher naming the bank reference or posting the
same bank leg, and stops on imported-account contras; journal decisions carry
exact snapshots and are revalidated under the writer lock. Negative
`not_booked_by` snapshots and positive `existing_vouchers` snapshots must match
the current registry version/content hash or the write is refused with
`STALE_BANK_DECISION`; bare numeric selectors are refused on a journal home.

## Writer and crash points

`voucher_journal_bank::apply_bank_batch` (statement import) and
`apply_bank_exception` (dismiss/reinstate) use the shared sidecar lock,
`BEGIN IMMEDIATE`, savepoint, `changeset` header/front and checkpoint protocol:
request-ID replay returns the recorded result; a reused request ID with another
intent logs only `IDEMPOTENCY_KEY_REUSE`; domain refusals roll back to the
savepoint and append only the rejection; storage failures roll back with no
rejection. A whole batch is one changeset; all matching, snapshot validation,
leg distinctness, period/fiscal gates (including the bank booking date for link
changes) and owner checks happen inside the lock. A conflicting or preview
batch rolls back everything (facts, links, observations, new vouchers) and
logs one rejection per conflict only when writing.

Crash points match R2 and are exercised by a test for each boundary:

| Crash point | After recovery |
|---|---|
| before pre-commit pending write / before COMMIT | no pending or stale pending discarded; no bank fact, link, observation, voucher or changeset changed |
| after pending write before COMMIT | pending ahead of DB equals old checkpoint; discarded; nothing changed |
| after COMMIT before checkpoint promotion | pending equals DB and is promoted; whole batch/exception is present |
| after promotion | DB and checkpoint both hold the whole change |
| refusal before rejection COMMIT | nothing changed, not even a rejection |
| refusal after rejection COMMIT before promotion | pending rejection head promoted; only the rejection was added |

A batch that changes nothing (same statement reimported, all events already
observed in that artifact, or dismissed) appends no changeset and leaves the
checkpoint unchanged, reporting the current owner or dismissal.

## Independent verifier

`journal_verifier_bank::verify_bank_facts` reads `bank_event`, `bank_link`,
`bank_observation`, content/registry, changesets/ops, headers, period/year
transitions and definitions with its own SQL and its own replay state. It
proves from the log:

1. Every `bank.record` creates an immutable fact once (later facts identical),
   adds at most one previously-unseen observation per `(event, artifact)`, sets
   exactly one link with an existing live owner whose current content has a
   matching leg, and adds the idempotency alias only on first binding without
   replacing an existing alias.
2. Every active link has a distinct matching leg; no voucher is left owning an
   event without one, including after every `voucher.revise`; no `voucher.void`
   is unaccompanied by the dismissal of its linked events.
3. Every `bank.dismiss` is human-actor, has a nonblank reason/header, dismisses
   a sole owner at its exact snapshot, and is paired with that owner's
   `voucher.void` in the same changeset; every `bank.reinstate` is human-actor
   with nonblank reason, reverses only a dismissal, carries a valid exact
   snapshot and matching leg, and is paired with `voucher.restore` when binding
   the dismissal's void voucher.
4. Link changes (record-bind, dismiss, reinstate) satisfy the period/fiscal
   year gates at the historical header-bound state for both the bank booking
   date and the owner's posting date.
5. Replayed facts, links and observations equal the stored tables both ways
   (every column and every row, no orphan fact/observation/link); a tampered
   link target, stale snapshot, missing op, altered fact or truncated tail is
   reported. No event is active without a live owner and no row is present
   without its changeset op.

The R2 verifier dispatches to this module after replaying voucher ops and
compares idempotency aliases added by `bank.record`; the bank module does not
call writer replay/decode helpers. `verify_journal` counts bank events, active
links, dismissals and observations in its report.

## Gate-off and public surface

The legacy v9 `Ledger::init/open` path, legacy bank tables and CLI `import camt`
keep their existing behavior and bytes; `BankBatch` only gains an optional
change envelope and snapshot-shaped journal selectors, ignored/refused only on
the gate-off path as before. Gate-on homes resolve `preview_bank_batch`,
`seal_bank_batch` and `bank_source_observations` through the journal path and
add `Ledger::dismiss_bank_event`, `reinstate_bank_event`,
`journal_bank_event` and `list_journal_bank_events`. No CLI command or guide
path enables the gate, so no user-guide/`--help` behavior changes; new ledger
errors are classified in the CLI's exhaustive classifier.
