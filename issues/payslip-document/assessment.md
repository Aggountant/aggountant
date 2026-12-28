# Assessment: payslip document

Reviewed snapshot `4df825e`; the fixes are in `398fd8c`. The finder inspected
the complete diff and the host checked every candidate with the built binary
and a regression before fixing it.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| F1 | [Grouped IBAN bypassed the privacy check](review.md#f1--must-fix-a-grouped-iban-bypassed-the-private-identifier-check) | CONFIRMED: `FI21 1234 5600 0007 85` was accepted by the old token check | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: scan grouped IBAN runs and refuse without echoing |
| F2 | [Date parse echoed the rejected value](review.md#f2--must-fix-income-date-deserialization-echoed-a-rejected-value) | CONFIRMED: `Date::parse` error text was forwarded to stderr | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: parse payslip dates in the field-named boundary without echoing |
| F3 | [Conflicting profile contact survived an explicit Business ID](review.md#f3--should-fix-a-conflicting-profiles-contact-could-survive-an-explicit-business-id) | CONFIRMED: the contact was chosen independently of the selected ID | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX, applied: tie each home contact to its profile's Business ID |

**Counts:** FIX 3, FIX WITH CARE 0, SPIN-OFF 0, DISCUSS 0, DROP 0. No new issue
was warranted. The review was routine; no verifier call was made and no finding
was left unresolved.
