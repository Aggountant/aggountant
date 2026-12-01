# Result: vat-unfiled-correction-tie

## Root cause

The wall clock on the aarch64 host steps backwards. Measured on the gate
host (an Apple-virtualization Linux guest, clocksource `arch_sys_counter`):
`CLOCK_REALTIME` jumps back about 105 ms every 20 seconds, regularly.
`unfiled_vat_corrections` compared a correction voucher's `sealed_at` with
the dispatch time of the Run whose return is in force. Both are wall-clock
readings. In the test the correction is sealed about 45 ms before the
replacement is dispatched. When a step fell between the two, the dispatch
time read earlier than the seal time, and the correction was reported as
unfiled. The issue suspected different clocks or precisions; that was not it.
All three timestamps (voucher seal, journal event, filing record) come from
the same clock at nanosecond precision. The clock itself is not monotonic.

The flaw also worked the other way. A correction sealed just after the first
return's dispatch could read as earlier and be missed
(`status_of_a_filed_period_names_the_corrections_no_filing_covers` was
exposed to that too).

## Fix

A return a `file-vat` Run sent covers exactly the vouchers its approved
proposal was bound to. The dispatch guard sends only while the period's VAT
vouchers still give the proposal's voucher-source fingerprint, and sealed
vouchers are only appended, with increasing numbers. So the covered vouchers
are the prefix, by voucher number, of today's VAT vouchers whose fingerprint
is the Run's. Status finds that prefix, and every correction after it is
unfiled. No clock is involved. The fingerprint rule is now one function
shared by the proposal and status, and its hash preimage is unchanged.

The review found and fixed two cases the old rule already got wrong: an
earlier replacement, or a rejected attempt, that sent the same request bytes
over fewer vouchers. Only the Run the filing record names, at the filing's
place in the period, now counts.

Manual filings record nothing about what they covered, so they keep the
recording-time rule. Filed as `manual-vat-filing-clock-order` (unlaned).

## Could production `file-vat status` be affected?

Yes in principle, but not realistically with the step size measured here.
Both production homes would see the same rule. A false "unfiled correction"
needs a correction sealed within one clock step (about 0.1 s here) before
the return's dispatch. A missed one needs a correction sealed within one step
after it. In a real home, the seal and the approval that dispatches are
separate human actions, seconds to days apart, so a 0.1 s step cannot
reorder them. A large clock correction could: a machine whose clock was
minutes off and then corrected, or a home moved between machines with skewed
clocks. That holds for both directions, and the fix removes the exposure for
Run-sent returns. The same-bytes cases F1 and F2 (see `review.md`) were real
logic defects independent of the clock, but they need an unusual replacement
history. Nothing indicates either happened in a real home.

The same decision feeds the `VAT_REPLACEMENT_DUE` attention item of
`file-vat preview`, so the fix covers both.

## Acceptance criteria

- [x] The test passes 200 consecutive runs: the whole
  `file_vat_replacement` suite (24 tests) ran 200 times in a row on the
  aarch64 host without a failure. Before that, 200 more runs in 4 parallel
  streams also passed.
- [x] Root cause and production impact stated above.
- [x] No change to stored filings, vouchers or hashes; no store migration.
  Status only reads.

## Tests

- `a_correction_the_replacement_covered_stays_filed_whatever_its_seal_time`
  and `a_correction_sealed_after_the_filing_is_unfiled_whatever_its_seal_time`
  reproduce the tie deterministically. They restamp the correction's
  `sealed_at` (provenance outside the fiscal hash) as a stepped clock would
  have left it. Both fail on the old code.
- `a_replacement_repeating_an_earlier_one_covers_the_corrections_since` (F1)
  and
  `a_rejected_attempt_with_the_same_bytes_does_not_shrink_what_the_replacement_covers`
  (F2). Each fails without its fix.
- `scripts/ci-local.sh` passed on the rebased branch.

## Review

`/llm-review` at critical rigor (finder `gpt-6-astra`, verifier
`claude-fable-5-2`, two calls) and an assessment: `review.md`,
`assessment.md`. Both confirmed findings were fixed.
