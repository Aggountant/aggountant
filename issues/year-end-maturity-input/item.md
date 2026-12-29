---
created: 2026-12-28
updated: 2026-12-29
type: feature
status: done
priority: normal
provenance: ai-review
source_ref: taskfleet:01may1dj0pehf4x93kw79p62dw/review-finding:F2
review_source: ai-review
originating_run: 01may1dj0pehf4x93kw79p62dw
originating_run_kind: spinoff
labels:
- ai-review-model:gpt-6-astra
assessment_classification: CONFIRMED
assessment_outcome: SPIN_OFF
review_confidence: High on computation; medium-high on intended account semantics
review_severity: P1 / must-fix
review_target: 48dabc3..b87bcc0
lane: year-end
blocked_by: ['@year-end-document-interview']
preparation: ready
closed: 2026-12-29
closed_by: agent
---

# Record the long-term portion of receivables and debt in year-end statements

## Description

## Problem

Annex V of Government Decree 1753/2015 (PMA, Finlex) requires the long-term portion of receivables and liabilities to be distinguished. The bundled chart can distinguish some short- and long-term debt by account. A generic receivable or payable account does not bind maturity to an individual balance, and the chart does not offer a dedicated long-term trade receivable. For example, a trade receivable for EUR 10,000 due 18 months after fiscal year-end appears as current if the whole amount stays on the trade receivables account. The close tells the preparer which balances it treated as current and asks for a reclassification or separate statutory presentation; it cannot encode this split for every category.

## Expected

Allow the user to record the long-term portion of an otherwise ambiguous closing balance by account (explicit zero means they confirmed it is all current). Validate the amount against the projected post-adjustment balance and the account's actual side. Bind the input and result to the approval; a changed balance must invalidate the prior classification when it changes the demonstrated figures or makes the split invalid. Cover trade receivables, payables and mixed current/long-term balances. Preserve previously sealed statement bytes. Keep the distinction between maturity and economic classification: a long-term trade receivable is still a trade receivable, not a financial investment.

## Resolution

### 2026-12-29T10:35:33Z · @agent

Done. The optional versioned maturity schedule records the evidenced long-term portion (including explicit zero) in the close input, validates it against the projected statements and chart, shows the split rows in the draft, binds supplemental rows in the statements hash/gate/archive, reuses the verified prior supplement, feeds scheduled debt into the loans question, and lets the owner confirm the derived due-date list with one answer. Result, review and assessment are beside the issue.
