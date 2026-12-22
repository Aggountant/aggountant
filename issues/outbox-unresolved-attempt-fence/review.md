# Focused review: outbox unresolved-attempt fence

Risk: an external filing or payment cannot be taken back, but failing closed must not eliminate legitimate reconciliation, receipt replay, or confirmed-absence retry. Finder reviewed the working-tree implementation; the independent verifier was given the executable diff through `5bdb153`.

- Finder: `gpt-6-astra`, call `987da0b8eb7c41d5be636b6a8d4bbf11`.
- Independent retry-classification verifier: `claude-fable-5-2`, call `53affac4be814c31acf310d8d9074fdc`. Found no unsafe permit in the reviewed dispatch paths. Confirmed the fix and tests for F1, and identified the following over-refusals and guidance gaps.

## F1 — Should fix: an interruption after the fiscal commit can leave a settled filing fenced

`crates/process/src/file_vat/recovery.rs` (`Route::FiscalLanded`) and `crates/process/src/file_vat.rs` (`record_manual_vat`). The fiscal write and outbox settlement are separate durable operations. With an unknown attempt, stopping after the fiscal write can leave a real filing wrongly fenced and its replacement blocked. The initial implementation's fiscal-landed path only repaired the journal, while a repeated manual first filing hit the Ledger's already-filed check.

The automatic repair now requires the Run's recorded fiscal slot and approved request, and settles the exact pending attempt without a send. Repeating manual completion with the same evidence repairs the matching slot without adding a fiscal record. The regression tests simulate both fiscal-commit gaps through the real Ledger and assert that the fence clears and the number of submitted/recorded filings stays unchanged.

The finder asked to see the diff to confirm ownership of the gap. A local comparison against `0f851f3` confirmed both outbox settlement writes and the missing repair were part of this slice, not the stacked base.

## F2 — Should fix: an older not-filed closure cannot authorize its legitimate retry after upgrade

`file_vat/recovery.rs` did not accept `Skipped` runs while an old outbox without a settlement row still fenced the attempt. The original run can now fetch fresh evidence using the existing reconciliation rule, excluding all checks before the old closure. Comparing timestamps in old journals would not reliably identify the attempt after a restore. A test drops the settlement table to reproduce the old schema, insists on two fresh checks, and verifies one new send. Older adoption and manual completion use the fiscal recovery from F1. No live homes were inspected; the test establishes reachability independently of existing customer data.

## F3 — Should fix: status and the dispatch refusal can name different next steps

The existing-fiscal-evidence path was in `file_vat/status.rs` only. Both surfaces now resolve the same pending entries through `pending_vat_recovery_message`: continue the matching reconciliation or repeat the exact manual recording before suggesting backup restoration.

## F4 — Should fix the hint: an uncertain scripted payment cannot be resolved by retrying

`file-vat user-pays` still suggested using `file-vat retry` after an existing send. It now tells the user to check with the bank and not to pay again while uncertain. No live bank or payroll submit adapter implements this recovery path today; adding one is outside this slice. No speculative issue filed.

## F5 — Should fix: an explicit retry did not name the evidence it relied on

`Broker::submit_after_verified_absence` now checks that the caller names the same attempt as the durable absence record. The test refuses old intent even after a later attempt receives a newer absence record, then sends with the matching intent.

## F6 — Dropped: unconventional success codes on scripted adapters

Both the remote code handling and lack of a live adapter on this route predate the change. The scripted 202/204 scenario does not establish a current production impact; direct VAT receiptless success and live Incomes Register ambiguity use their own classifiers.

## Verification

The independent review traced valid receipt replay, absence-confirmed retries, new replacement keys, crash before dispatch, and definite transport retries. It separately traced refusals after an in-flight crash, an ambiguous response, a lost VAT Run, or a recorded filing, and inspected every process submit caller. The local tests cover each dispatch class with scripted transport or loopback mocks; no authority or bank was called.
