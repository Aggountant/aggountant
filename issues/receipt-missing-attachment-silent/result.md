# Result: receipt-missing-attachment-silent

A receipt can no longer be sealed without its evidence by accident.

## What changed

- `capture-receipt record --dry-run` always reports `attachment_present` and a
  `warnings` list. A receipt without an attachment gets `ATTACHMENT_MISSING`,
  naming its natural key and description; the human summary prints
  `attachment: MISSING` and the warning. The Ledger's own validation warnings,
  which were computed and dropped before, are passed through too.
- Recording a receipt with neither `source.attachment_ref` nor
  `source.no_attachment: {"reason": "..."}` is refused with
  `CAPTURE_ATTACHMENT_REQUIRED` (nothing written). With the statement the
  receipt seals; the reason is appended to the voucher description as
  `[liite puuttuu: <reason>]`, bound into the source fingerprint and so into
  the approval, and the dry-run warns `ATTACHMENT_ABSENCE_STATED`. Both at once
  is `CAPTURE_ATTACHMENT_CONFLICT`; a blank or untrimmed reason is
  `CAPTURE_FACT_REQUIRED`.
- The exact retry of a receipt sealed without attachment before this rule
  still replays (new read-only `Ledger::source_seal_would_replay`); the same
  content under an unused key is refused.
- `artifact attach` prints `attachment_ref` (and still `artifact_ref`, same
  value); the receipt input accepts `artifact_ref` as an alias, and both keys
  at once are refused by serde.
- `--help`, the skill `capture-receipt`, the guide (record-receipts and error
  codes, fi and en), the practice month script and the CHANGELOG state the
  rule.

## Decisions

- Refusal rather than a warning bound to the approval: existing synthetic tests
  recorded receipts without an attachment only because they never attached
  one; the parent conductor chose refusal and the tests now attach a file.
- The reason is recorded in the description, not a new voucher field: no
  model, wire or store change, and every listing already prints it.

## Other inputs checked

- `import camt seal`: the attachment is always the statement file itself; no
  silent null.
- `voucher seal`: `attachment_ref` stays optional, because corrections,
  payroll, sales and closing entries legitimately have none; `voucher
  validate` already reports `attachment_present`. Not changed.
- `capture-receipt start` (the consult Run, off the default path): its draft's
  `attachment_ref` is still optional and silent. Not changed; proposed as a
  follow-up.
- Expense claims take an optional `evidence` list; out of this slice's scope.

## Compatibility

Sealed vouchers and hashes are unchanged; source fingerprints and preparation
hashes of inputs without the statement are byte-identical (golden test against
values produced by the previous build). No store migration.

## Tests

`crates/process/tests/structured_receipt.rs`: batch dry-run with one receipt
lacking evidence, stated absence, conflict and blank reason, alias, golden
hashes, pre-rule replay. `crates/cli/tests/capture_structured_cli.rs`: JSON and
human dry-run output, refusal, stated absence on `voucher show`, `artifact
attach` keys. `scripts/ci-local.sh` passes, including the user-guide gate.
Review: `review.md`, `assessment.md`.
