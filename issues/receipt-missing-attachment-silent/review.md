# Review of receipt-missing-attachment-silent

`/llm-review`, routine rigor. Finder: gpt-6-astra (one call). Verifier: none;
the one candidate was confirmed locally by a regression test that failed
against the reviewed code, so a second model had nothing left to decide.
Scope: the slice's first commit (HEAD~1..HEAD at review time), with the issue
text and `crates/process/src/capture_receipt.rs` attached. Risk class: sealing
path (a refusal added in front of the Ledger seal; source fingerprint and
preparation hash compatibility).

## F1 (must-fix): a receipt sealed without attachment before the rule cannot replay

- Location: `crates/process/src/capture_receipt.rs`, `record_structured_receipt`.
- Claim: the new `CAPTURE_ATTACHMENT_REQUIRED` check ran before the Ledger's
  idempotent replay. A receipt sealed by the earlier build with neither an
  attachment nor a reason has an unchanged fingerprint and preparation hash,
  but its exact retry was refused instead of returning the existing voucher.
  Following the error's advice (adding a reason) changes the fingerprint and
  description, so the same natural key then conflicts, and an agent tempted to
  change the key would book the purchase twice.
- Evidence: local regression test
  `a_receipt_sealed_without_attachment_before_the_rule_still_replays` seals the
  prepared draft the way the earlier build did and retries; it failed with
  `CAPTURE_ATTACHMENT_REQUIRED` before the fix.
- Fix: the approved-hash check runs first; the attachment refusal is skipped
  only when `Ledger::source_seal_would_replay` (new, read-only) finds the
  natural key already sealed with the same request hash and source
  fingerprint, so the seal can only replay. The same content under an unused
  key is still refused (asserted in the same test).

## Dropped candidates

None.

## Coverage

Read: the diff, `Ledger::validate_seal` and `seal_with_provenance`, the
fingerprint and preparation-hash code. Tested: process and CLI suites,
`scripts/ci-local.sh`. Pinned golden fingerprints and preparation hashes for a
receipt with an attachment and one with neither, produced by the build before
this slice. Not covered: the consult path (`capture-receipt start`), whose
draft also takes an optional attachment; see result.md.
