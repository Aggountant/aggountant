# Assessment: year-end integration and dry-run comparison (independent second review)

Review: [review-opus.md](review-opus.md). All three findings were confirmed locally, fixed in `184199f`, and covered by tests.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F3 | Entered comparison refused when the opening voucher is dated inside the closing year | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (fixed in `184199f`) |
| F4 | Sealed previous year unprojectable in the PMA layout blocked every later close | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (fixed in `184199f`) |
| F5 | First-year warning reported only the first split opening posting amount | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (fixed in `184199f`) |

FIX: 3   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

F3: with no earlier-year activity, entered comparison now checks its own rows, balance and result, records the skipped opening cross-check, and still refuses a wrong result row.
F4: a sealed previous year the current layout cannot project accepts entered adopted rows; without them the error and dry-run `comparison-required` blocker name the account and remedy.
F5: warning uses the aggregated opening balance or sums the first touching voucher's postings, covered by a split-posting test.
