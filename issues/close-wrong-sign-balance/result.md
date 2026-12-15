# Close reviews flag wrong-sign balances

Period close and `ApproveTaseErittelyt` show `CLOSE_WRONG_SIGN_BALANCE` per
account. The check uses the normal-positive balance already calculated for the
balance specifications and the existing KPA receivables and short- and
long-term debt rows. The bundled chart's long-term receivables account is also
checked; its statement row is Investments. Other investment accounts and
accumulated depreciation are excluded. If openings are unavailable, period
close skips this check: movement-only balances could flag a normal payment of
a prior-year invoice.

## Decisions for later review

Warn rather than block. An opposite-side balance may be genuine, and the total
alone cannot decide how it arose or which entry should be corrected. This check
does not change balances, postings or the year-end artifacts.

Follow-up: decide how genuine opposite-side balances should be presented in the
financial statements. The warning identifies them but does not move them to
the opposite side. Use explicit chart roles if further account distinctions are needed; see
`contra-accounts-fiscal-periods`.
