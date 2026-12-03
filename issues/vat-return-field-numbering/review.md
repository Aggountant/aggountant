# Review: vat-return-field-numbering

- Skill: `/llm-review`, rigor **critical**: the change touches what is
  transcribed into an authority return, the bytes sent to the Tax
  Administration, and run state written by earlier builds. A wrong mapping
  would put amounts into another field of a filed return without any error.
- Scope: `380255d..4a1f5ee` (the byte pin in `crates/broker`, the
  `VatReturnField` rework in `crates/domain/src/vat/filing.rs`, the sed rename
  across the workspace, `crates/process/src/file_vat.rs`, the CLI help, tests,
  the user guide, the `vero-fi` skill, CHANGELOG), then the fix below.
- Finder: `gpt-6-astra`, one call with the diff and the four hard constraints
  (FileVATReturn bytes unchanged; stored state keeps its meaning; every number
  shown as the Tax Administration's is the VSRALVKV code; the rename keeps
  each variant's meaning). Answer: no findings.
- Verifier: `claude-fable-5-2`, one call. The finder came back clean on a
  high-risk surface, so one focused false-negative question: is any
  serialization of the changed types persisted, hashed, or deserialized from
  what an earlier build wrote, so that an old run, record or approval fails or
  changes meaning? Two model calls in total.
- Risk class: authority filing content and data integrity of stored run state.

## F1 (should-fix): the shown form was the type's default serialization

- Location: `crates/domain/src/vat/filing.rs`, `impl Serialize for
  VatReturnFields` (as of `4a1f5ee`).
- Claim (verifier): `VatReturnFields` serialized as the display list by
  default, and the storage form needed a named method. Before this slice the
  run state was written exactly as `serde_json::to_value(&filing.fields)`.
  Code written later in that old pattern would compile and store codes where
  the stored keys belong; `VatFiling` and `DerivedVatFigures` still derived
  `Serialize`, so the hazard was one call away.
- Evidence: local read. No current call site did it (the verifier's sink
  table and a grep agree), so it is latent, not a present defect.
- Fix: `VatReturnFields` has no `Serialize`. A writer picks `rows()` (the
  preview uses `#[serde(serialize_with = "VatReturnFields::serialize_rows")]`)
  or `to_stored_value()`. `VatFiling` and `DerivedVatFigures`, never
  serialized, drop the derive.

## Verified, no finding

- Persisted or hashed sinks (verifier's table, checked locally):
  `FileVatState.filing_fields` is the only one. It is written with
  `to_stored_value()`, which gives the same bytes as before (the `serde_json`
  `preserve_order` feature is off, so both sort by key), and it is read with
  `from_stored_value()`. Gate hashes, the sent hash, the outbox key, the
  voucher-source fingerprint, journal payloads, `ReplacementState` and the
  fiscal store hold no field numbers.
- Stored-key and element-name mapping: all 17 arms checked against the enum at
  `380255d` and against `api_field`. The byte pin
  `every_field_projects_to_the_same_bytes_as_before` was committed before the
  rename and passes after it.
- Behaviour change on the read path (verifier): the state comparison is now
  typed. Stored amounts go through the strict `Money` parser, and the only
  string an earlier build could have written that the parser refuses is
  `-0.00`, which no derivation produces. `Money` equality is numeric
  (`rust_decimal`), not textual. Every field amount has two decimals, so the
  result is the same.

## Dropped

None. The finder proposed nothing. The verifier also noted that the doc
comment on `Money` in `crates/model/src/newtype.rs` claims that equality is
scale-sensitive, which `rust_decimal` does not do. That predates this slice,
is outside its files, and no code here depends on it; it is recorded in the
result, not filed.

## Coverage

Read: the whole diff, `file_vat.rs` state read and write paths, the broker
projection and differences, the CLI preview wiring, every user-guide page
and skill that named field numbers. Tested: the workspace test suite,
`scripts/ci-local.sh`, and the user-guide gate (practice month against the
built binary). Outside scope: how an agent words its presentation of the
fields (skill prose only), and the Ilmoitin.fi file format beyond the field
codes, since aggountant does not write one.
