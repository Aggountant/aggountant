## Decisions for later review

- Use one offline Statistics Finland list. The rates update refreshes it and
  its attribution together. Do not select different lists by trip date.
- Keep the user's name on the place and the derived Finnish code or confirmed
  foreign country in the dated workplace assertion. The PII store already
  holds assertion JSON: omitting the new field on earlier rows preserves their
  digest without migrating the register. A legacy workplace with only foreign
  free text needs a new, explicit confirmation.
- Compare location in one domain function on overlapping writes and on trips
  with a secondary endpoint. Mixed Finnish/foreign pairs pass the location
  check; two foreign workplaces are outside the program's comparison, not
  ruled out for tax. The read-only diagnostic reports unresolved non-superseded
  assertions and unasserted trip places; the doctor command is not part of this
  slice.
- A replacement place does not receive a different role while an in-force fact
  still names its predecessor. Correct the linked fact before using it on a trip.
  If two legacy entries are unresolved, use the existing retraction and
  correction path rather than accepting an unverified comparison.

## Verification

- `scripts/ci-local.sh` passed: formatting, clippy, dependency audit, stable
  and Rust 1.89 workspace builds and tests, and both user guides.
- The 308 bundled code/name pairs match Statistics Finland's Finnish and
  Swedish source lists. The notice is present in `aggountant --help` and
  alongside the list in the domain package.
- Synthetic pre-feature register tests show the old digest is unchanged and
  that a bilingual secondary pair cannot clear draft review, earn scheduled
  allowances or qualify for a linked lodging reimbursement. An unrelated
  receipt can still be recorded. No production data was used; draft approval
  and sealing were not exercised because they are not implemented here.
- The [review](review.md) and [assessment](assessment.md) record two confirmed
  fixes. Both model calls have the verified receipt
  `2026-12-22-llm-review-claimant-municipality-codes`.
