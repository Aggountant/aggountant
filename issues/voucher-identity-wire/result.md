# Result: voucher-identity-wire

## What changed

- `crates/model/src/voucher.rs`:
  - Added `VoucherId` for the two disjoint forms: generated
    `v-<32 lowercase hex>` (16 OS random bytes hashed with
    `SHA256("voucher-id/v1:" || bytes)`, first 128 bits) and migrated
    `legacy-<decimal>`. Parsing is strict, serde uses the canonical string, and
    legacy IDs expose their old number only as identity metadata.
  - Added injectable `VoucherIdEntropy` with `OsEntropy` (using `getrandom`) and
    `generate_with` / `generate_unused_with`; collision lookups retry fresh
    draws up to a bounded limit and fail closed on entropy failure or exhausted
    collision attempts.
  - Added `VoucherIdPrefix` requiring `v-` plus 8 to 32 lowercase hex digits,
    with `resolve` over a caller-supplied history including void entries;
    distinct matching IDs are refused as ambiguous, repeated occurrences of one
    ID resolve to it.
  - Added `VoucherSnapshot { id, version, content_hash }` with strict serde and
    positive version validation.
  - Extracted `VoucherFields` as the shared validated accounting fields (dates,
    description, postings, attachment/evidence, chart, buyer VAT ID, VAT
    expansions, VAT-period correction, structured correction target) used by
    both body schemas.
  - Added `VoucherBodyV2`, a numberless hashed body carrying the full ID with
    record type `voucher-v2`, `schema_version = 2` and `wire_version = 1` (the
    canonicalization profile is unchanged), reusing the legacy posting, VAT
    expansion and evidence encoding and adding optional `corrects:
    VoucherSnapshot`. `VoucherDraft` can carry that structured target; the
    legacy numbered body refuses such a draft rather than dropping the binding.
- `crates/wire/src/lib.rs`: added `seal_voucher_body_v2`,
  `decode_voucher_body_v2(stored, owner_id)` and `verify_voucher_body_v2`.
  The v2 strict read path rejects unknown members (including any `number`,
  `final_number`, zero or null), wrong record tag/schema/wire version,
  non-canonical bytes, unbalanced bodies and an ID that differs from its owner;
  legacy `decode_voucher_body` / `verify_voucher` / `seal_voucher` and the
  golden fixture are unchanged.
- Added model and wire tests for the fixed ID vectors, strict parsing, distinct
  IDs for identical drafts, collision retry, entropy exhaustion, prefix rules,
  snapshot strictness, shared fields, structured correction target/hash
  binding, canonical v2 bytes/hash, and all strict-codec refusals.
- Added `sha2` and `getrandom` to `aggountant-model` (and `getrandom` to the
  workspace dependency table); no new third-party version was introduced.

No golden bytes or chain hashes of existing vouchers changed. No store, CLI,
process, skills, CHANGELOG or user-guide change is part of this slice; nothing
in the running program writes the new body yet.

## How it was verified

- `cargo test -p aggountant-model -p aggountant-wire`: unit, integration and
  golden tests pass, including the unchanged `wire-v1` golden bytes/hash and
  the new refusals and ID/formula cases.
- `scripts/ci-local.sh` passed on the final tree (fmt, clippy `-D warnings`,
  cargo-deny, stable and MSRV 1.89 build and full workspace tests, and the
  user-guide check including site build and practice month), with
  `CARGO_TARGET_DIR` under this worktree's `history/` and
  `CARGO_BUILD_JOBS=4`.
- Focused `/llm-review` with `gpt-6-astra` (call
  `0e8f33b74ca5469ba9fd44e583c38252`, follow-up call
  `20e0f88ed05d4a68b74cf911b934960c`, recorded in the model-performance
  corpus as `2026-12-28-llm-review-voucher-identity-wire` with receipt
  `2026-12-28-llm-review-voucher-identity-wire`) and `/assess-findings` are
  stored in `review.md`, `assessment.md` and `assessment.json` beside this
  issue. Both confirmed findings were fixed in `73624c6` before landing.

## What was not done / not covered

- No store, schema, CLI, process, skill, guide or changelog change: the issue
  excludes them and other workers own `crates/ledger`.
- Target liveness under a write lock, reservation/registry lookup in the store
  and the new schema activation remain for later slices (R2+).
- No separate `wire-v2` golden directory was added because `wire_version`
  stays 1 (same JCS profile) and the new body's canonical bytes and hash are
  pinned in its integration test; the existing `wire-v1` golden remains
  verified.
- The model reviewer did static inspection only and did not run builds/tests;
  local commands above are the test evidence.

## Decisions for later review

1. **ID generator as trait plus functions, not a stateful generator type.**
   Choice: `VoucherId::generate`, `generate_with(&mut impl VoucherIdEntropy)`
   and `generate_unused_with(entropy, is_taken)` with a bounded retry count.
   Alternatives: a `VoucherIdGenerator` struct owning reservations, or a
   random-bytes crate with a seeded RNG.
   Reason: the store owns reservations and registry; a predicate over a
   closure lets R2 check both without adding shared mutable state to Model.
   Tests inject a scripted entropy source; production uses OS entropy and
   fails closed.
2. **New body named `VoucherBodyV2` with `record_type: "voucher-v2"` and
   `schema_version: 2`, keeping `wire_version: 1`.**
   Alternatives: reuse record type `"voucher"` with only a schema bump, or
   call it `VoucherContent` to match the future table name.
   Reason: `wire_version` owns the canonicalization profile (unchanged), while
   the distinct record tag and schema version make the two body shapes
   unconfusable; `VoucherBody` remains the legacy codec and `voucher_content`
   remains the storage table concept for R2.
3. **Shared fields include the structured `corrects` snapshot, but legacy
   bodies cannot carry it.**
   Choice: `VoucherDraft`/`VoucherFields`/`VoucherBodyV2` accept optional
   `corrects: VoucherSnapshot`; legacy `VoucherBody::from_draft` refuses a
   draft that has one, and V2 refuses self-correction.
   Alternatives: leave correction links outside the body until a later slice,
   or add an optional member to the legacy wire (forbidden because legacy
   bytes/hashes must not change).
   Reason: the binding plan requires the corrected `(id, version, hash)` to be
   bound separately from `corrects_vat_period`; silently dropping it from a
   legacy seal would lose the binding, while the old bytes must remain valid.
4. **Prefix lookup is `v-`-prefixed and over caller-supplied history.**
   Choice: `VoucherIdPrefix::parse` requires `v-` plus 8..=32 lowercase hex
   digits; `resolve` takes an iterator of IDs and treats repeated occurrences
   of the same ID as one match.
   Alternatives: accept bare hex prefixes or deduplicate inside the caller.
   Reason: the CLI canon rejects bare numbers in new input and the plan lets a
   human cite a unique prefix; accepting duplicates avoids false ambiguity when
   a history projection repeats a voucher ID.
5. **Snapshot version is a positive `u64` and `content_hash` is the existing
   `Hash`.**
   Alternatives: a separate version newtype or carrying a permanent number in
   the snapshot.
   Reason: the plan's reference snapshot is `(id, version, content_hash)`;
   number assignment is separate and optional, so keeping it out avoids
   conflating a preview/confirmed number with identity.
