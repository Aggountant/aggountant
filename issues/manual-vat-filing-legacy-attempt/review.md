# Focused review: legacy manual VAT filing settlement

Risk: a production bookkeeping outbox settlement and manual filing path must not record a filing that never happened or allow another send. The finder was asked about the diff from `b607971f` and reviewed the working tree at `cf5b964b`; the follow-up fixes are in `474bf212`.

- Finder: `gpt-6-astra`, call `bafc933a0b074af0a63e832fcc3383ac`, role `finder`.
- No verifier call: the routine review's two candidates were settled by local evidence and focused tests. No failed attempts.

## F1 — Should fix: recovery commands did not quote shell-special evidence references

`crates/process/src/file_vat/recovery.rs` (`manual_completion_command`). `validate_evidence_ref` permits shell characters such as parentheses and apostrophes. Interpolating a recorded reference directly made the printed command fail when copied.

Fixed by quoting an evidence argument only when it contains characters outside a conservative plain set, including embedded single quotes. Added `manual_completion_command_quotes_shell_special_references`; ordinary references remain readable without quotes.

## F2 — Must fix: repeating an older replacement settlement could record a fictitious filing

`crates/process/src/file_vat.rs` (`record_manual_vat`). The settlement branch only matched a slot while its outbox attempt was still pending. A legacy home with manual replacement A, a later manual replacement B, and A's pending attempt settles A correctly on the first call; a repeated call after a lost answer found no pending slot and fell through to `replace_vat_filing`, where the Ledger's idempotency checks only the latest filing. A was then appended as a new filing in force.

Fixed by treating an exact repeat of an already recorded manual filing as a no-write replay before recording a new filing; plain second manual completion without remote-status evidence keeps its existing `PERIOD_TRANSITION_CONFLICT` refusal. Added `repeating_an_older_replacement_settlement_records_no_second_filing`, which records A and B, drops the resolution table, settles A twice and asserts the filing history is unchanged.

## Verification

The finder could not execute git in its environment and reviewed the tree at `cf5b964b`; the delta was checked locally against `b607971f` and both findings were confirmed in the changed code. No other candidates were raised. The local tests cover the legacy closed-Run manual filing, legacy reconciled adoption, later-slot manual replacement, stale absence evidence after a retry timeout, and exact-repeat settlement. Full `scripts/ci-local.sh` passed after the fixes, including the bilingual guide check. No authority or network was contacted in these tests.
