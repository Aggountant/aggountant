# Plan — voucher reversal conversion (R4a)

This converts the gated editable-voucher journal (R1–R4) to the rewritten
`issues/editable-vouchers/plan.md`: every accepted entry stays, a change
reverses its inputs and posts fresh entries in one changeset, and a logical slot
gets the next number of one series when posted and keeps it for ever. The gate stays a library opening
parameter; gate-off homes keep schema v9 and their existing code paths and
bytes. No user command, process reference, consumer format or real-home
migration is added here.

## What stays, what changes, what goes

**Stays:** the strict legacy `VoucherBody` and numberless `VoucherBodyV2`
codecs and their goldens; the gated `EditableVouchersGate`; the single
`BEGIN IMMEDIATE` writer, savepoint, request-id replay/reuse split, rejection
chain, sidecar lock, durable pending/trusted checkpoint protocol and its crash
injection points; `voucher_content` chain and immutable `(seq, id)` ownership;
`changeset`/`changeset_op` chains, framing and header bindings; period,
fiscal-year and attribution tables and their transitions; rejection
classification; bank facts (`bank_event`, `bank_observation`, matching and
import candidates); correction-link protection; gate-off legacy store.

**Changes:**

* Model/wire gain the typed `SlotId`, `DocumentId` (`d-<32 hex>`, entropy
  derived, collision checked), and the third canonical tagged body
  `Reversal { id, target: VoucherSnapshot, target_seq }` with a strict decoder.
  `VoucherBodyV2` and `VoucherFields` keep their strict codecs and bytes.
* Domain gains the signed-effect projection over ordinary and reversal entries:
  ordinary postings contribute their signed leg and derived VAT figures;
  a reversal contributes the exact negation of every target leg (same account,
  currency, date and dimensions, debit/credit swapped in order) and the negation
  of every VAT total and returned field after the original's own line rounding,
  preserving keys including zero and non-taxable cases. Reversed postings never
  pass through the ordinary expansion direction validation, so
  `model/src/vat_expansion.rs` stays strict.
* Journal schema is v11 (fresh gate-on homes only; no converter for the trial
  v10 store, which exists only in tests):
  * `voucher_registry` loses `final_no`, gains immutable `document_id` and
    nullable `slot_id` (null on reversals). State is `live` (v1), `void` (v2,
    retired) or `reversal` (v1, terminal). Content pointer is immutable.
  * New `voucher_slot(slot_id, document_id, origin_cs, current_entry_id,
    number)`: current representative is nullable and unique; number is unique
    positive and immutable once assigned, and a retired slot keeps it for ever.
    `slot_id` is its first ordinary entry ID.
  * New `reversal_of(reversal_id PK, target_id UNIQUE, target_version,
    target_hash, target_seq, origin_cs)` (unique on both ends).
  * New `voucher_evidence` map for later supporting evidence links.
  * `voucher_link`, `idempotency`, bank tables, period/year/attribution,
    rejections and `chain_head` remain, with bank links naming live ordinary
    entries and transferred explicitly on replacement.
* Entry operations per changeset: `voucher.create` (fresh ordinary entry, with
  its slot before/after and logical origin), `voucher.retire` (live ordinary
  entry becomes void v2; the paired reversal is named) and `voucher.reverse`
  (fresh reversal entry + `reversal_of` row). A retirement and a reversal are
  paired exactly once in the same changeset, each reversal targets one live
  ordinary entry, and no reversal targets a reversal.
* Number assignment as a null-id changeset op `number.assign` per new slot:
  next number is the highest number ever assigned plus one, serialized in
  request order under the writer lock. Ops are the append-only authority;
  `voucher_slot` is the replayable derived projection compared both ways by the
  verifier.
* Period close records its `period.transition` in one changeset; no number
  changes. Approval binds ordered live `(slot, entry snapshot, number)` and the
  period predecessor; no preview labels, no `old_h`, no close-time assignment
  and no lock states.
* Bank dismissal retires its sole owner and reverses it in the same changeset;
  reinstatement either binds an existing live matching leg or recreates the
  owner as a fresh entry in its old slot (fresh ID, never a revived ID), with
  the slot's number kept and bank links explicitly transferred.
* Business operations provided for R5–R7: create, edit 1→1, split 1→many
  (named continuing part), merge many→1 (named survivor, same document),
  void 1→0, undo of a voucher changeset (fresh recreation of prior inputs),
  rebook against a retired void snapshot, supplemental evidence attachment.

**Goes:** same-ID revision and content versions under one ID; `voucher.revise`,
`voucher.void` and pointer `voucher.restore`; void-only writes; R3 month
forecasts/preview labels/`old_h`/close `number.assigned`; the numbering
verifier's density proof; the trial v10 schema compatibility path.

## Tables and projections

`voucher_registry(id, state, version, content_seq, document_id, slot_id,
created_cs, created_idx, last_cs, origin_cs, producer)` — `document_id`,
`slot_id`, `content_seq`, `created_*` and `producer` immutable; state only
`live→void` (v1→v2) or terminal `reversal` v1. `origin_cs` is the logical
origin changeset used to validate nested undo (a new entry carries its own
changeset, an edit output carries the edit changeset, an undo output restores
the prior entry's logical origin).

`voucher_slot(slot_id PK, document_id, origin_cs, current_entry_id UNIQUE NULL,
number UNIQUE NULL CHECK(number IS NULL OR number >= 1))` — slot_id/document_id
immutable; `number` can be set once from null and is immutable after that and is
never cleared, so every assigned number is owned by one slot for ever; unique
across slots so two live slots never share one.

`reversal_of` and `voucher_evidence` are immutable/append-only. Content rows
carry reserved internal per-entry provenance keys for entries without external
keys; external natural keys live only in `idempotency` → original entry ID and
request digest forever.

## Operations and crash identity

A changeset is one complete set under the one writer:

* **Create** (new document + new slot): `voucher.create` + `number.assign`
  (highest ever assigned + 1), in request order.
* **Edit 1→1** (same slot, document and number): all inputs retire/reverse,
  one fresh `voucher.create` with the same slot; no number op.
* **Split 1→many**: input retires/reverses; outputs (all same document) post in
  request order; the explicitly named continuing part stays in the input slot
  and keeps its number, the others get new slots and the next numbers in
  request order; account/currency net is conserved.
* **Merge many→1**: inputs (same document) retire/reverse; one fresh entry posts
  in the explicitly named survivor slot and keeps its number; absorbed slots
  retire but keep their numbers in history; account/currency net is conserved.
* **Void 1→0**: input retires/reverses; its slot retires and keeps its number.
* **Undo** of a voucher changeset: reverse all current outputs of the target
  changeset and recreate every prior input as a fresh entry in its logical
  slot with its original fields/evidence and number. Every restored slot keeps
  the same number; links map to fresh IDs; a second undo of the same target or
  undo of an undo is refused.
* **Rebook**: against the exact still-effective stand-alone void snapshot,
  same document, no live representative or prior rebooking, approved current
  sibling snapshots and missing amount; posts a fresh entry in a new slot in an
  eligible open period, keeps original keys/document, records the successor and
  blocks stale undo.
* **Evidence** (`evidence.attached`) changes no accounting, resets no undo
  origin, and never modifies amounts/versions.
* **Bank dismissal** retires/reverses its sole owner and nulls the link; the
  owner slot keeps its number in history. **Reinstatement** binds to an
  existing live matching unused leg (retired slot untouched) or recreates the
  owner as a fresh entry in the old slot (fresh ID) with the same number.

Crash points are the existing writer boundaries (before pending publish, after
pending before COMMIT, after COMMIT before promotion, after promotion; and the
two refusal boundaries). Because every operation—entry ops, slot updates,
number ops, links and bank state—is written inside the same savepoint and
changeset, a crash before COMMIT leaves nothing (pending ahead of DB is
discarded), and a crash after COMMIT leaves the whole set (pending promoted).
Exact request-id retries replay the recorded result (including historical
snapshots after later changes); the same request id with another intent logs
only a rejection. Refusals roll back to the savepoint and append only the
rejection.

## Independent verifier proof

`journal_verifier.rs` keeps its own SQL reads, canonical encoder, framing,
hashes and replay state (no writer replay/decode helper). It replays from
genesis and checks at every historical boundary:

1. content chain contiguous and canonical; every content row claimed by exactly
   one `voucher.create` or `voucher.reverse`; strict decode of V2 vs reversal
   tags; owner ID equality; reversal metadata reserved tokens; no orphan
   content.
2. changeset chain, header fields, foreign log heads non-decreasing and exact
   period-head continuity; one state op per affected entry ID per changeset.
3. entry replay: create/retire/reverse state transitions and versions, exact
   target snapshot and sequence, one live input per reversal and one reversal
   per retired input in the same set, no reversal of reversal, unique
   `reversal_of` both ways, document and slot map equality, slot current entry
   uniqueness, logical origin values, correction links and target protection,
   idempotency aliases, evidence attachments, rebook claims, undo target rules
   (not itself undo, not undone twice, outputs originate from target, restored
   prior origins and links).
4. number replay from ops: each `number.assign` assigns the next number
   (highest assigned + 1, without a skip or reuse) to one slot at posting;
   number bindings never change; every live slot has its number; every slot
   without a live entry is explained by a retirement; no two live slots share
   a number; the number register matches. Replayed slot rows and
   reversal/evidence projections equal stored tables both ways.
5. period transitions, ordered close member bindings and historical
   posting/VAT gates against header-bound verified prefixes; bank
   facts/links/observations and explicit link transfers; rejections and trusted
   checkpoint.
6. signed-effect comparison: net of all signed rows equals the independently
   selected live snapshot net; field presence and source lists come only from
   live originals.

Tamper tests in the verifier cover swapped numbers even dense, a reused or
skipped number, a number moved off its slot, duplicate reversal target, omitted
pairing, stale snapshot, wrong owner, wrong document/slot, changed close member
order/snapshot, omitted/extra number op, reversed-account tamper, and stale
resume/checkpoint truncation.

## Tests to add/update

* VAT shapes (tagged domestic sales/purchase, partial deductibility, zero-rated,
  margin, reverse charge full/partial with zero-rounded leg, domestic input
  expansion, NoVat expansion, multi-line receipt, credit): reversal cancels
  every account and VAT field to the cent; signed-row sum equals live totals;
  returns/field presence/source lists from live originals; direction check
  unloosened.
* Lifecycle: edit keeps number/date move keeps number; 100→60+40→100 split/
  merge; nested undo; unchanged siblings; void/absorbed slot keeps number in
  history and is never reused; undo restores same slot and number; bank
  dismissal/reinstatement keep number; failure after reversal rolls back
  everything; crash at every boundary.
* Numbers: next number at posting; no skip/reuse across voids and closes;
  competing allocators; split/merge survivors/new parts; retry and reclose;
  two live never share; number register explains every retired number with
  when/why/by whom/replacements.
* Lineage: old entry → document, reason, current document entries; reversal →
  target/siblings; prefix/ambiguous selector; document evidence.
* Verifier tamper for each R4a class above.
* Extend the randomized source-document test with edit, split, merge, void,
  undo, close/reopen/reclose and bank dismissal/reinstatement, checking
  completeness, raw signed net, sequential unique number assignment and
  immutable number owners after every step.
