# Assessment: voucher-identity-wire

Assessed the [focused review](review.md) against the R1 code at `bc773bd`
(rebased on `fed3813`). Both findings were confirmed and fixed in `73624c6`;
no issue was filed from the review.

| Finding | Confirmation | Likelihood | Readability | Architectural impact | Confidence | Decision and evidence |
| --- | --- | --- | --- | --- | --- | --- |
| F1: new body could not bind a structured correction target | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX, applied: the numberless body, shared fields and draft carry optional `corrects: VoucherSnapshot` separate from `corrects_vat_period`; legacy bodies refuse a draft carrying one and keep their bytes unchanged; self-correction refused; tests cover hash change on a changed target. |
| F2: prefix resolution treated repeated identical IDs as ambiguous | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: `resolve` reports ambiguity only for distinct matching IDs; tests cover repeated identical and repeated-plus-distinct histories. |

**Counts:** FIX 2, FIX WITH CARE 0, SPIN-OFF 0, DISCUSS 0, DROP 0.

## Simplicity

The slice adds one shared `VoucherFields` type instead of duplicating
validation and accessors between the legacy body and the numberless body.
`VoucherSnapshot` is reused as the correction target in the draft, shared
fields and v2 wire form; the legacy wire struct is untouched. ID generation is
a small `VoucherIdEntropy` trait with the OS implementation as the default and
closures for collision checks, so no generator framework or reservation state
is introduced here. No store, CLI, process, guide or future-slice editing
machinery is added.
