# Focused review: `aggountant doctor` missing attachments

Snapshot: `bb7c329d` reviewed against base `dbd18015`; fixes landed in
`489e2d5b` (final diff `dbd18015..489e2d5b`).

| Role | Model | Call ID |
| --- | --- | --- |
| Finder | `gpt-6-astra` | `1171eea51fb7427fa85c819885723349` |
| Same-thread exact-diff continuation | `gpt-6-astra` | `62404120de1c49f8bb9cec1deef70a4b` |

The finder inspected the commit and source; its context request for the exact
diff was answered in the same thread with `git diff dbd18015..HEAD` attached.
Both calls returned successfully; neither ran builds or tests.

## F1 — Must fix: retained unverified fiscal data suppressed an uncertain-filing warning

`crates/cli/src/doctor.rs`, `voucher_chain` and `run`. The first commit kept
`ctx.fiscal` after a failed chain check so the attachment check could read the
snapshot. Because `runs` later passes that snapshot to `run_diagnostics` and a
positive filing count settles a journal uncertainty, a damaged chain with an
unknown VAT filing could have hidden the “Do not resend” warning. This was
confirmed locally by reading the `runs`/`filings` order and the process
diagnostic path. Fixed in `489e2d5b` by reading attachment references before
the chain check and restoring the original consume-on-failure behaviour; a
`file_vat_status_cli` regression corrupts `chain_head` and checks the warning
survives. The continuation confirmed the resolution.

## F2 — Must fix: existing test expectation broke on the new skipped check

`crates/cli/tests/it/file_vat_status_cli.rs`, the unreadable-fiscal loop.
With no readable fiscal store, both `ledger.voucher_chain` and the new
`ledger.artifact_references` are skipped, so the test's exact skipped count of
1 became 2. Fixed in `489e2d5b` by expecting two skipped checks and asserting
both IDs. The continuation confirmed the resolution.

## Unresolved and dropped findings

None. The continuation reported no additional must-fix or should-fix findings
in the final diff.

## Simplicity and coverage

The ledger exposes the existing content-addressed blob path and a read-only
attachment-reference projection from the fiscal snapshot; logic is not
duplicated in the CLI. The doctor check reuses the ordered check list, reports
counts in the message and keeps attachment identifiers out of output. Older
recognised voucher forms and vouchers without an attachment produce no alarm;
an unjudgeable reference is named by voucher number and reason. Existence is
checked only, not content hashes, because hashing every referenced attachment
on each doctor run would scale with total attachment bytes.

The review covered the final diff, the neighbouring fiscal snapshot and run
diagnostic paths, the CLI tests, the bilingual guide pages, help text and
changelog. The finder did not execute the test suite; the local worker ran the
focused tests and the full gate separately.
