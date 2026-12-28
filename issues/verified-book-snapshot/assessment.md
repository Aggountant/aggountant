# Assessment: verified book snapshot

Reviewed snapshot `2a5a450`; fix is in `92eccb0`. [Review and evidence](review.md).

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| F1 | [Raw-snapshot consumers bypass existing voucher integrity checks](review.md#f1--must-fix-raw-snapshot-consumers-bypass-existing-voucher-integrity-checks) | CONFIRMED | RARE | IMPROVES | MINOR | HIGH | FIX, applied: snapshot accessors now run the same local checks as `decode_view` with the existing `VOUCHER_READ_CORRUPT` / `VOUCHER_NOT_FOUND` codes, and close-year keys use one checked snapshot read. |

**Counts:** FIX 1, FIX WITH CARE 0, SPIN-OFF 0, DISCUSS 0, DROP 0. No new issue
was filed; the only finding was fixed in the slice.

## Simplicity

The fix reuses the existing local consistency rules from `decode_view` rather
than adding a second validation model, and keeps full-chain verification where
it already belonged (report, export, VAT preview, close-year statement
computation). `Ledger::close_year_voucher_keys` replaces one-snapshot-per-
attributed-voucher reads with one snapshot and a checked per-voucher lookup;
there is no cache and no schema change.
