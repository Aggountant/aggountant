# Review: voucher-identity-wire

- Scope: the diff of this slice over `feature/voucher-model` (base `fed3813`):
  `crates/model/src/{voucher,error,lib}.rs`, `crates/wire/src/lib.rs`, their
  tests, and the `aggountant-model` dependency additions (`sha2`, `getrandom`).
  No store, CLI, process or user-guide file is changed.
- Method: `/llm-review`, routine rigor. Finder `gpt-6-astra`, call
  `0e8f33b74ca5469ba9fd44e583c38252`; context-request follow-up on the same
  thread, call `20e0f88ed05d4a68b74cf911b934960c`. No verifier call: both
  candidates were settled against the binding plan and local tests, and the
  changes add types and codecs only (no running path changes). The first
  wrapper invocation was malformed (`consult-llm` passed after `--`), exited 2
  before any model call and is recorded as failed attempt
  `62333ab4974b4af286d7b2b2b013b894`; the corrected invocation is the call
  above.
- Snapshot reviewed: the R1 code commits rebased on `fed3813`
  (`d85f92f`, `73624c6`, `bc773bd`). The finder's first pass read the working
  checkout before the rebase and asked for `git diff` and `git status`; the
  follow-up was given the final diff and confirmed both findings resolved. The
  finder noted the pre-rebase diff contained reverse differences from the
  upstream verified-snapshot work; the rebase onto `fed3813` removed those
  from this branch's diff.

## F1 — Must fix: new body could not bind a structured correction target

- Location: `crates/model/src/voucher.rs` (`VoucherBodyV2Wire`,
  `VoucherFields`, `VoucherDraft`).
- Claim: `plan.md` ("What the number promises", "Storage and proof") requires a
  corrected voucher's ID and exact version/hash to be bound separately from
  `corrects_vat_period`, and the new canonical body to carry validated
  correction references. The first implementation only carried
  `corrects_vat_period`; a structured correction target could not be committed
  into the hashed body, and a changed target would leave canonical bytes and
  hash unchanged.
- Local evidence: confirmed in the first wire struct and field set; the only
  snapshot field was unused by either body.
- Fix applied in `73624c6`: `VoucherBodyV2` carries optional
  `corrects: VoucherSnapshot` through `VoucherFields` and `VoucherDraft`
  (`with_corrects`). The legacy `VoucherBody::from_draft` refuses a draft
  carrying one rather than silently dropping it, and legacy wire bytes are
  unchanged. Self-correction is rejected. Tests cover draft/serde round-trip,
  legacy refusal, self-target refusal, and that changing the target changes
  canonical bytes and chain hash. The follow-up call confirmed F1 resolved.

## F2 — Should fix: repeated occurrences of one ID were reported as ambiguous

- Location: `crates/model/src/voucher.rs` (`VoucherIdPrefix::resolve`).
- Claim: prefix resolution must refuse distinct matching IDs, not two
  occurrences of the same ID in the input history. The first version returned
  `AMBIGUOUS_VOUCHER_ID_PREFIX` whenever a second matching item was seen, even
  when it was the same ID; even a full 32-digit ID failed if projection history
  contained the ID twice, and more digits could not resolve it.
- Local evidence: confirmed by reading `resolve`; no uniqueness precondition
  was stated.
- Fix applied in `73624c6`: ambiguity is reported only when
  `previous != id`; tests cover repeated-identical and repeated-plus-distinct
  histories. The follow-up call confirmed F2 resolved.

## Remaining findings

None after the follow-up call: "No remaining findings in the R1 model/wire
changes." It noted static inspection only (no builds/tests run by the model).

## Dropped candidates

None.

## Coverage

Read by the finder and host: the final diff, `crates/model/src/voucher.rs`,
`crates/model/src/error.rs`, `crates/wire/src/lib.rs`, both new test modules
and the existing golden tests, `issues/voucher-identity-wire/item.md` and
`issues/editable-vouchers/plan.md`. Tested locally: model and wire unit,
integration and golden tests; full `scripts/ci-local.sh` (fmt, clippy,
cargo-deny, stable and MSRV builds/tests, user-guide check) on the final tree.
Outside scope: store integration, owner/liveness checks for correction targets,
and anything written by the program using the new body (later slices).
