---
created: 2026-12-29
updated: 2026-12-29
type: feature
status: done
priority: normal
provenance: other
provenance_detail: Maintainer-requested year-end document implementation slice
source_ref: taskfleet:01mb067akqapgf36csrwbvaw2k/slice:interview
originating_run: 01mb067akqapgf36csrwbvaw2k
originating_run_kind: spinoff
preparation: ready
related: ['@year-end-document', '@year-end-maturity-input']
lane: year-end
lane_seq: 50
blocked_by: ['@year-end-document-draft']
closed: 2026-12-29
closed_by: agent
---

# Keep the year-end interview and derive the disclosures

## Description

The close currently knows depreciation methods, not the answers behind the notes. Implement [slice 2](../year-end-document/plan.md#2-answer-the-interview) of @year-end-document, excluding maturity schedule input and approval, sealing and export.

## Acceptance criteria

- [x] The draft shows numbered, conditional questions in plain Finnish, with book evidence, legal reasons and invented examples. The catalogue maps every rule to derivation, a question or a named refusal.
- [x] One update records one answer, reads back its note text and reduces the open questions. Corrections retain old evidence; changed dependencies reopen answers; stale, unsupported and contradictory inputs fail by name.
- [x] The private fiscal-interval evidence file is versioned, durable, concurrency-safe and documented for backup. No answers enter logs or change the ledger.
- [x] Independently verify the prototype figures and class tests, including the condensed micro layout. Walk both examples through the interview, correction, dependency change and impossible input using the built CLI and guide.
- [x] Inspect unanswered, partial and complete drafts at 390 px, 1440 px and on A4, retaining both examples' endpoints. Keep maturity gaps visible.
- [x] Update both guide languages, skill, help, errors and changelog; record final checks, focused review and assessment beside this issue.

## Comments

### 2026-12-29T06:19:57Z · @agent

The maturity schedule in this slice also answers @year-end-maturity-input; close that issue with this one if its criteria are met.

### 2026-12-29T07:24:24Z · @agent

Split: the maturity schedule goes to @year-end-maturity-input, done after this slice on the same branch, so that the interview stays reviewable. Unresolved splits stay named in the draft until then.

## Decisions

### 2026-12-29T08:58:32Z · @agent

Second round, scope settled: the program checks an amount where the books hold it and otherwise records the preparer's wording with its source; the board answers for the wording. Rare disclosures (own shares, revaluations, guarantees and pensions for management, group facts) do not need a reconciliation of their own. Changes in equity and registered depreciation are derived from the books, because every company has them. The questions are reworked: one concrete thing at a time, and one question for everything that rarely happens.
