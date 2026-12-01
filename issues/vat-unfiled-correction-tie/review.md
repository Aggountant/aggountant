# Review: vat-unfiled-correction-tie

- Skill: `/llm-review`, rigor **critical**: the change decides whether
  `file-vat status` and `file-vat preview` say a replacement return is due.
  A false "unfiled" invites a needless replacement return to the Tax
  Administration; a missed one leaves the return in force short of the books
  without saying so.
- Scope: the slice's first commit against `9df0836`
  (`crates/process/src/file_vat/status.rs`, `crates/process/src/file_vat.rs`,
  the ledger doc comment, tests, CHANGELOG), then the fixes below.
- Finder: `gpt-6-astra`, one call (diff, `status.rs`, `file_vat.rs`, the
  ledger, the issue). Verifier: `claude-fable-5-2`, one call: a focused
  false-negative question on the boundary the change relies on (is there any
  path that records a Run's filing when the books did not match its stored
  fingerprint, or without an `EffectExecuting` event). Two model calls.
- Risk class: authority filing decision (needless or missed replacement).

## F1 (must-fix): a replacement repeating earlier bytes was judged by the earlier Run

- Location: `crates/process/src/file_vat/status.rs`, `unfiled_vat_corrections`,
  the selection of Runs by `filing_sent_hash` and the `min` over their covers.
- Claim: Runs were matched to the filing in force by request hash alone. The
  request carries neither the replacement generation nor the voucher set, so
  replacement A (535.50), B (586.50) and C (535.50 again, after a correction
  and its credit note) send identical bytes in A and C. The smaller cover (A's)
  won, and the corrections C covered were reported unfiled; `file-vat replace`
  would then be refused as changing nothing.
- Evidence: local read; reproduced by
  `a_replacement_repeating_an_earlier_one_covers_the_corrections_since`, which
  fails with `[3, 4]` without the fix. The finder noted the old clock rule had
  the same flaw (min over dispatch times), so it is pre-existing, not a
  regression.
- Fix: a Run counts only at the filing's place in the period
  (`replaces_filings() + 1 == filing`).

## F2 (must-fix): a rejected attempt with the same bytes shrank the cover

- Location: as F1.
- Claim (verifier): the same-generation sibling of F1. A replacement Run that
  dispatched and was rejected, then two corrections that cancel out, then a
  second replacement with the same bytes and outbox key: both Runs match hash
  and generation, and the rejected Run's smaller cover wins.
- Evidence: reproduced by
  `a_rejected_attempt_with_the_same_bytes_does_not_shrink_what_the_replacement_covers`,
  which fails with `[3, 4]` without the fix. Pre-existing under the clock rule
  as well.
- Fix: when the filing record names its Run (every Run-recorded filing does:
  `record_filing` acquires the authority with the Run id), only that Run
  counts. The test also asserts the first return's record names its Run.

## Boundary question (verifier): no path found

The verifier traced every filing send (`run_submit_filing`, reached from
`answer_file_vat` and `resume_file_vat`, both through
`assert_current_filing_proposal` and an `EffectExecuting` append before the
send) and the three recording sites (delivered, outbox receipt in recovery,
adoption by value), and found no way to record a Run's filing without that
Run's `EffectExecuting` or while the books differed from its fingerprint. It
also noted that the proposal's bytes and fingerprint are written together once
at start and re-checked before every send and reconcile, so the cover is fixed
by the approved bytes. Adoption without a fingerprint re-check is harmless: a
correction sealed in between has a higher number and lands in the unfiled
suffix. A legacy journal without `EffectExecuting` falls to the clock rule,
not to a wrong prefix.

## Dropped

None. Both candidates were confirmed by failing tests.

## Coverage and residual risk

Read: the diff, `status.rs`, `file_vat.rs`, `file_vat/recovery.rs`, the
ledger's `vat_period_vouchers`, `vat_filings` and the fiscal snapshot order.
Tested: the whole `aggountant-process` suite, the 200-run loop.
Residual: manual filings keep the wall-clock rule (filed as
`manual-vat-filing-clock-order`). `filing_run_with_receipt` in the same file
still picks the first succeeded Run by hash for the status query; in the
A→B→A case it would name A's run id while querying identical bytes, so the
answer is right and only the run id shown differs. Not changed here.
