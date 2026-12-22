# Assessment: Incomes Register duplicate-report recovery

| # | Finding | Confirmation | Likelihood | Readability | Architecture | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | A manual receipt can affirm unverified wage content | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F2 | A reused wage delivery reference can adopt an earlier report as the new payload | CONFIRMED | OCCASIONAL after a restore | NEUTRAL | MAJOR | HIGH | SPIN_OFF |
| F3 | Additional item errors prevent the dedicated duplicate guidance | CONFIRMED | RARE | NEUTRAL | MINOR | MED | DROP (1b: retains the cautious fallback without claiming more than the feedback proves) |
| F4 | A cancelled employer report can cause an unsettled duplicate with no exit | UNABLE_TO_VERIFY | — | — | — | LOW | DROP (1a: no evidenced response for that case) |

**F1:** Fixed. Manual receipts cannot attest to the exact approved content, even if the journal does not contain a duplicate marker. Covered by the process and CLI tests on both toolchains.

**F2:** Local identity and status code establish the gap; the 2026 technical-interface guide confirms that a status query can select a record by the payer's delivery reference. Preserve the finding as an unlaned issue. Its design boundary is provenance for wage status replay after lost history, not detection of a reused report reference. A broader change must still permit recovery after a real timeout and must not reopen an existing outbox fence.

**Simplicity:** Send and status use the same XML interpretation, share the duplicate journal code and guidance, and use the existing manual completion, receipt and correction paths. The implementation does not invent an acceptance from a duplicate response, add a retry option, or write new outbox resolution state.
