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
