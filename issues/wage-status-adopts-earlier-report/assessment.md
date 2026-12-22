# Assessment: original wage status correlation

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | The initial comparison marker appeared as a definitive rejection in correction status | CONFIRMED | REGULAR | IMPROVES | NONE | HIGH | FIX — implemented and asserted in the restore regression |
| F2 | Known delivery reuse could verify a changed identity when the timestamp matched | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX — parent approved parking known reuse even for an identical replay |
| F3 | Process test did not distinguish its query time from the delivery time | CONFIRMED | REGULAR | IMPROVES | NONE | HIGH | FIX — query at a later instant in the ordinary-timeout test |
| F4 | A retained attempt predating an older execution marker could still be presented as the new proposal | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX — require the request hash for an earlier local attempt; regression models the retained outbox and a later marker |

The possible status ambiguity if a timeout masks reuse and the new bytes keep the old timestamp is real. It is the remaining product tradeoff recorded in `result.md`, not an additional issue filed by this worker. Synchronous success and feedback precision observations had no authority evidence establishing a failure; the existing behavior stays. The patch reuses the established outbox fence, receipt format and manual command. The only new comparison on the wire path is the original wage status timestamp; employer and correction identities retain their checks.

Finder and verifier assessments were recorded and both call IDs were verified as logged.
