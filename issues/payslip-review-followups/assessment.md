# Assessment: payslip review follow-ups

Reviewed snapshot `cfc33a53`; the fixes are in `a03dae7a`. The finder inspected
the complete diff and the host checked every candidate with a focused
regression before fixing it.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| F1 | [An IBAN with an appended suffix escaped detection](review.md#f1--must-fix-an-iban-with-an-appended-suffix-escaped-detection) | CONFIRMED: `FI2112345600000785202701` passed the boundary-only scanner | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: check valid IBAN prefixes at their country length |
| F2 | [Grouped identifier variants still reached the document](review.md#f2--must-fix-grouped-identifier-variants-still-reached-the-document) | CONFIRMED: `010101-A-123N`, `FI 21 …` and `FI-21-…` passed the guards | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: accept grouping separators in the identity and IBAN parsers |
| F3 | [A phone number could borrow its checksum letter from a word](review.md#f3--should-fix-a-phone-number-could-borrow-its-checksum-letter-from-a-word) | CONFIRMED: `010 190 900 palkka-asiat` was read as a personal identity code | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: scan the original text and require a boundary after a separatorless code |

**Counts:** FIX 3, FIX WITH CARE 0, SPIN-OFF 0, DISCUSS 0, DROP 0. No new
issue was warranted. The review was routine; no verifier call was made and no
finding was left unresolved.
