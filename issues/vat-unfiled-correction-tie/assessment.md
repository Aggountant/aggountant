# Assessment of the vat-unfiled-correction-tie review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | A replacement repeating earlier bytes was judged by the earlier Run | CONFIRMED | RARE | NEUTRAL | MINOR | HIGH | FIX (confirmed, data integrity) — applied |
| F2 | A rejected attempt with the same bytes shrank the cover | CONFIRMED | RARE | NEUTRAL | MINOR | HIGH | FIX (confirmed, data integrity) — applied |

FIX: 2   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1 and F2 need a period whose replacements return to an earlier figure, or
  a rejected replacement followed by one with identical bytes after
  corrections that cancel out. Rare, but the result would be a status that
  asks for a replacement which `file-vat replace` then refuses, so it is
  fixed rather than closed. Both were present under the old clock rule too.
  Fixed by counting only the Run the filing record names, at the filing's
  place in the period; each has a test that fails without the fix.

No confirmed finding remains open. The manual-filing residual is filed as
`manual-vat-filing-clock-order` (unlaned).

## Simplicity

- Reused: the Run's stored `voucher_source_fingerprint` (no new state), the
  fingerprint rule itself, now one function (`voucher_source_fingerprint`)
  shared by the proposal and status instead of a second copy, and the
  filing record's existing `run_id`.
- Repetition removed: the fingerprint's hash preimage was written once inline
  in `derive_verified_filing`; status needed the same digest over prefixes,
  so it was extracted rather than duplicated. The preimage is byte-identical,
  which every existing dispatch-guard test exercises.
- Left out on purpose: a store migration recording what a manual filing
  covered (the issue forbids one; filed separately), a wall-clock tolerance
  (it would only move the wrong answer), and any change to how vouchers or
  filings are written.
