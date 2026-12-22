# Assessment: outbox unresolved-attempt fence

| # | Finding | Confirmation | Likelihood | Readability | Architecture | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | The fiscal commit can land before outbox settlement | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F2 | A legacy closure cannot authorize its retry after an upgrade | CONFIRMED | OCCASIONAL | NEUTRAL | MODERATE | HIGH | FIX_WITH_CARE |
| F3 | Status and dispatch give different recovery instructions | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |
| F4 | Payment refusal suggests an unsafe retry route | CONFIRMED | OCCASIONAL in scripted use | IMPROVES | NONE | HIGH | FIX (text only) |
| F5 | Explicit retry could refer to newer evidence than the caller saw | CONFIRMED | RARE | IMPROVES | MINOR | HIGH | FIX |
| F6 | A scripted payment adapter labels an unlisted 2xx as rejected | CONFIRMED | RARE (scripted only) | NEUTRAL | MINOR | HIGH | DROP (1b) |

**F1:** The original path had separate durable writes but no way to finish the second write if the first had already landed. Repeat reconciliation now uses the Run's proven fiscal filing to settle the corresponding pending attempt. Repeating manual completion with the same evidence settles its slot without another fiscal write. The interrupted-reconcile and repeated-manual tests verify both paths through the real Ledger.

**F2–F3:** An old-schema fixture removes the settlement table after the Run's original two not-found answers. Status and dispatch point to the existing reconcile command, and one fresh answer is not enough. The fix deliberately avoids treating clock order in a restored home as proof of which send was checked.

**F4:** Updated the bank-payment refusal and its test. A live payment confirmation input is outside this slice; no live payment adapter was exercised or evidence of unmet live recovery shown.

**F5–F6:** A stale explicit attempt number is refused even when the newer attempt now has a confirmation. Unlisted scripted success codes were not changed; there is no corresponding live payment route and direct VAT classifies receiptless success separately.

**Simplicity:** Dispatch and status share one outbox uncertainty classification. Existing authority checks, per-attempt provenance, approval bytes, and fiscal evidence are reused. The only new durable fact is which attempt was settled and whether it was proven absent or recorded as filed. There is no journal reconstruction, new remote duplicate-detection mechanism, or generic override of uncertainty.
