# Assessment — voucher-reversal-conversion (R4a) focused review

- **Source review:** `issues/voucher-reversal-conversion/review.md`
- **Head assessed:** `1899647` after first-review fixes; later numbering-rule change `28aa5eb` removed the lock/tenure paths noted below.
- **Generated:** 2026-12-28T16:15:00Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Rebook accepted absorbed merge inputs and bank-dismissed owners | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX |
| F2 | Undo could map a bank link to a retired historical ID | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| F3 | Inverted slot-membership check in manual citation | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F4 | Bank dismissal did not reject split or merged owners | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| F5 | Replacement bank transfers bypassed the booking-date gate | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| F6 | Close approval hash included citation-lock status | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F7 | Number replay did not require reserve/release completeness | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX |
| F8 | Retirement replay allowed changing a locked tenure | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F9 | Signed-effect APIs read an unverified journal image | CONFIRMED | REGULAR | IMPROVES | MAJOR | HIGH | FIX |
| F10 | Gated calculations used synthetic creation-rank numbers | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |

FIX: 10   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: Confirmed in rebook eligibility; stand-alone void requirement enforced in writer/replay and tested.
- F2: Confirmed in undo link transfer; fresh IDs and origin restoration tested.
- F3: Confirmed in citation branch; corrected, then the lock API was removed by the immutable-number rule.
- F4: Confirmed in bank dismissal; split/merge ancestry refusal tested.
- F5: Confirmed in replacement transfer; booking/posting gate tests pass.
- F6: Confirmed in process content hash; informational lock fields excluded, later removed with locks.
- F7: Confirmed in numbering replay; completeness enforced, then replaced by assignment/retirement replay under the new rule.
- F8: Confirmed in retirement replay; derived slot state enforced, then lock fields removed by the new rule.
- F9: Confirmed in signed-effect reads; same-transaction verification and tamper test pass.
- F10: Confirmed in mapped snapshot; live slot number used and tested.
