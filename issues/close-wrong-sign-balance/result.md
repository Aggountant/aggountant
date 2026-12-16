# Wrong-sign balances block close approval

Period close and `ApproveTaseErittelyt` show `CLOSE_WRONG_SIGN_BALANCE` per
account. The check uses the normal-positive balance already calculated for the
balance specifications and the existing KPA receivables and short- and
long-term debt rows. The bundled chart's long-term receivables account is also
checked; its statement row is Investments. Other investment accounts and
accumulated depreciation are excluded. If openings are unavailable, period
close skips this check: movement-only balances could flag a normal payment of
a prior-year invoice.

The gate views list the affected accounts under `blocking_findings`. Approval
is refused before the answer is recorded. An opposite-side balance may be
genuine; the total alone cannot explain it. Reject the gate and reclassify
with a new entry in the open period or with a correction in a new year-end run.
The check does not move balances, alter postings or change the year-end
artifacts.

If the chart needs to distinguish an account whose opposite sign is valid,
see `contra-accounts-fiscal-periods`.
