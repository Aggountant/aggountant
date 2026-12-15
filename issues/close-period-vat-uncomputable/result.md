# Period close warns when VAT cannot be computed

Period preview and `ApproveClose` use the local VAT projection used by filing,
including the filing period of each sealed voucher. A computation refusal shows
`CLOSE_VAT_UNCOMPUTABLE` with the reason. A negative VAT total also points to
`vat-negative-period-filing`; the gate no longer says the return can be made from
those figures. This does not change `file-vat` or test whether a return can be
sent to the authority.

A warning is part of the approval content. If an already open gate gains a
warning after upgrading, reject and reopen the close so the approval binds
what is now shown. Warning-free content keeps its original hash.

## Decisions for later review

Warn rather than block. The month can be sealed even when aggountant cannot
compute the return, but the unresolved filing must remain visible to the person
approving the close. The handling of negative totals belongs to
`vat-negative-period-filing`.
