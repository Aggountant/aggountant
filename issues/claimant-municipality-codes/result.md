## Decisions for later review

- Use one offline Statistics Finland list. The rates update refreshes it and
  its attribution together. Do not select different lists by trip date.
- Keep the user's name on the place and the derived Finnish code or confirmed
  foreign country in the dated workplace assertion. The PII store already
  holds assertion JSON: omitting the new field on earlier rows preserves their
  digest without migrating the register. Explicit foreign places record country
  and locality as separate fields; a name that matches a Finnish municipality
  requires separate confirmation. SQLite stores this structured value as a
  BLOB in the existing column, leaving legacy text and the store version
  untouched. A legacy workplace with only foreign free text needs a new place
  and workplace correction; a previously inferred country code is not proof.
- Compare location in one domain function on overlapping writes and on trips
  with a secondary endpoint. Mixed Finnish/foreign pairs pass the location
  check; two foreign workplaces are outside the program's comparison, not
  ruled out for tax. Unresolved legacy places used only as endpoints do not
  block a trip when their municipality is not needed for comparison. Add a
  register diagnostic only with the doctor check that calls it.
- A replacement place does not receive a different role while an in-force fact
  still names its predecessor. Correct the linked fact before using it on a trip.
  If two legacy entries are unresolved, use the existing retraction and
  correction path rather than accepting an unverified comparison.

## Verification

- The original implementation passed `scripts/ci-local.sh`: formatting,
  clippy, dependency audit, stable and Rust 1.89 workspace builds and tests,
  and both user guides.
- The 308 bundled code/name pairs match Statistics Finland's Finnish and
  Swedish source lists. The notice is present in `aggountant --help` and
  alongside the list in the domain package.
- Synthetic pre-feature register tests show the old digest is unchanged and
  that a bilingual secondary pair cannot clear draft review, earn scheduled
  allowances or qualify for a linked lodging reimbursement. An unrelated
  receipt can still be recorded. No production data was used; draft approval
  and sealing were not exercised because they are not implemented here.
- The [review](review.md) and [assessment](assessment.md) record the original
  two confirmed fixes and the maintainer follow-up. The original model calls
  have the verified receipt `2026-12-22-llm-review-claimant-municipality-codes`.
  The follow-up review had no new findings; its three calls are recorded in
  the verified receipt `2026-12-22-llm-review-claimant-municipality-review-fixes`.
- The follow-up exercised all three Swedish colon names and their near misses
  through place registration, workplace writes and trip snapshots. It also
  tested an explicit foreign place after reopening, the separate confirmation
  for a Finnish-name collision, text and JSON echoes, and the difference
  between a role-less legacy endpoint and a legacy secondary in a comparison.
  The fixed binary also refused all four false-secondary snapshots in the
  actual synthetic registers written by the original PR binary. The older
  `main` binary still refuses the new claimant rows; the fixed binary keeps
  the old domestic facts digest and workplace JSON unchanged.
- The follow-up passed `scripts/ci-local.sh`, including stable and Rust 1.89
  workspace builds and tests, both user guides and the practice month. It did
  not recheck the source list or the mixed-pair tax premise.
