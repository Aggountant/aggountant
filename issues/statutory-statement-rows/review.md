# Focused review: statutory statement rows

GPT-6 Astra (`gpt-6-astra`) reviewed the initial implementation in `48dabc3..b87bcc0`, equivalent to the layout change in `f0df0a4..2074793` after rebasing. Finder call `bb3072cc6f6c4b179fb0fbc18d286b5b`; continuation with the exact diff `b66bbf6f1c4b4a43a70f723fa487c7c5`. This is one reviewer and one thread. The risk was a silently wrong statement or changed approved bytes. The first selector spelling was rejected before a model call; the configured Astra selector returned the review. Both actual call IDs were verified as logged under receipt `2026-12-28-llm-review-statutory-statement-rows`.

## F1 — Generic impairment understated operating profit (P1, high)

The previous `6100` mapping to Annex I item 7b used a generic impairment account for an expense that might instead belong in financial items. A EUR 500 impairment of current financial securities would understate operating profit but leave final profit and the balance-sheet identity unchanged. The chart and voucher validation permit this posting. The policy now names `6100` and refuses a nonzero balance. A direct securities fixture tests the refusal.

## F2 — Maturity omitted without enough information (P1, medium-high)

Generic trade receivables and payables do not encode maturity. A trade receivable due in 18 months would show the right Annex V nature but no long-term portion. Chart and close input do not impose a maturity limit on the posting. The parent decided to preserve the account-based presentation, but make the assumption visible and bound: both the dry run and the statement gate list the balances presented as current and explain how to handle a longer term. Explicit split input is filed under `@year-end-maturity-input`; no long-term trade receivable is reclassified to another economic category just to express maturity.

## Other evidence and scope

The continuation found no old-seal or approval-binding regression in the unchanged-chart scope. It examined the old null/absent field behavior, version dispatch and pinned provenance used at approval. Local checks used a home sealed by the unmodified binary and a copy paused before its final approval, not just fixtures made by the new build. See `result.md` for the archive recovery and verification evidence. No additional candidate remained; chart activation, official filing, and comparative columns were not reviewed. The solution uses the existing signed balance fold and gate binding; it deliberately does not introduce a second chart activation path or a separate micro row table.
