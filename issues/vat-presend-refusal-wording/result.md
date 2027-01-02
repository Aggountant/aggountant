# Pre-send VAT refusal wording

The first-return pre-send refusal now leads with OmaVero and
`file-vat complete-manual`, and says `file-vat status` shows only what
aggountant has recorded rather than the Tax Administration's status. The
replacement refusal cases keep their separate guidance, including reject and a
new preview. `VAT_FILING_NOT_FILEABLE` in `docs/user/en/reference/error-codes.md`
and `docs/user/fi/reference/error-codes.md` now names both the first-return and
the replacement case and their next steps.

A replacement whose period status drifted renders the two statuses as strings,
so the detail reads `changed from Processed to Being Processed since preview`
without JSON quotes. The CLI test asserts the exact unquoted detail.

No figure, authority request or condition for sending changed. No authority
service or real company home was contacted.

## Verification

- `crates/process` VAT tests and `crates/cli` `file_vat_cli` tests passed,
  including the refusal wording, catalogue tests and the replacement test that
  asserts the unquoted status detail.
- The CLI test `approving_a_restored_open_gate_does_not_send_an_already_filed_return`
  exercises the ordinary path against scripted mock responses in fresh
  processes: approve a first return whose period already reads `Filed`, read
  `run show`, take its one `next_command` and follow it to the rejected end.
- `scripts/ci-local.sh` passed (fmt, clippy, cargo-deny, stable and MSRV builds
  and tests, user-guide check and practice month).

## Decisions for later review

- Keep naming `file-vat status` in the first-return refusal, but explicitly say
  it reads only local records. Alternative: remove the command entirely.
  Kept with the qualification because the guide and error catalogue still refer
  to the local status and the user may need the local record, while the lead
  next step is now OmaVero and `complete-manual`.
- Split the first-return arm from the replacement
  `VAT_REPLACEMENT_CHANGES_NOTHING` arm instead of sharing one message.
  Alternative: leave one combined arm. Split so the first-return message leads
  with the manual route while a replacement that changes nothing keeps its
  replacement-specific command and wording.
