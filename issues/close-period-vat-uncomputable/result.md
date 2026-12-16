# Period close refuses approval when VAT cannot be computed

Period preview and `ApproveClose` use the local VAT projection used by filing,
including the filing period of each sealed voucher. A computation refusal shows
`CLOSE_VAT_UNCOMPUTABLE` with the reason. A negative VAT total also points to
`vat-negative-period-filing`; the gate no longer says the return can be made from
those figures. This does not change `file-vat` or test whether a return can be
sent to the authority.

The finding is part of the approval content (`blocking_findings`). Even a
close already open before an upgrade refuses approval while the finding is
present. Reject the gate to reopen the period. Finding-free content keeps its
original hash.

A correctly booked credit note can leave a period with a negative tax total.
Such a period remains open if the VAT projection cannot handle it; do not
alter valid books to get past the check. The handling of negative totals
belongs to `vat-negative-period-filing`.
