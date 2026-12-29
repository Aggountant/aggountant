---
created: 2026-12-29
updated: 2026-12-29
type: feature
status: in-progress
priority: normal
provenance: other
provenance_detail: Maintainer-requested year-end document implementation slice
source_ref: taskfleet:01mb067akqapgf36csrwbvaw2k/slice:draft
originating_run: 01mb067akqapgf36csrwbvaw2k
originating_run_kind: spinoff
preparation: ready
related: ['@year-end-document']
lane: year-end
lane_seq: 40
---

# Show the year-end draft from the close without changing the books

## Description

The close returns figures but the owner cannot read them as a draft before approval. Implement [slice 1](../year-end-document/plan.md#1-read-the-draft) of @year-end-document. Use the existing projection and show blockers without inventing comparisons or maturity splits. Check both examples on screen and paper.

## Acceptance Criteria

- [x] `close-year document show` works from ordinary close input and from `--run-id`, returning the draft file path, year, revision, stable keys, numbered points and next action, and writes the HTML draft.
- [x] The draft renders `Statements` in policy order with one display conversion for both columns, keeps the previous-year comparison type and dates, and never zero-fills a missing comparison or an unresolved maturity split; figures that cannot be computed are named as missing.
- [x] Blockers, warnings, maturity checks, tax status and the incomplete notes are visible in the draft; it has no signature or audit lines and repeats *Luonnos* on every printed page.
- [x] Showing the draft changes nothing in the books, the run or the archive, before start and at a gate.
- [x] Domain tests use both prototype examples transcribed independently (including prior-only rows, expense signs, maturity splits and non-calendar dates) and cover the plain-language rules for a loss, negative equity, no revenue, a first year and zero tax.
- [x] Both example drafts are checked at 390 and 1440 px and printed to A4; the rendered HTML files and AVIF A4 images are under `attachments/` and seen defects are fixed.
- [x] The user guide in Finnish and English, the close-year skill, `--help` and the error catalogue describe the draft.

## Resolution

### 2026-12-29T06:53:30Z · @agent

Slice 1 implemented and verified: close-year document show renders the read-only Selitys draft from input or run, names missing figures and incomplete notes, leaves home unchanged, and ships both examples and A4 AVIF attachments. Local CI green; focused Astra review findings fixed.

## Reopen Notes — 2026-12-29

_Add rationale for reopening here._

## Comments

### 2026-12-29T06:54:28Z · @agent

Reopened after comparing the rendered drafts with the chosen direction: rows have no hierarchy and no plain-language explanation, the count of missing points misleads, account and row codes reach the owner, and the draft is written where the owner may not be able to open it.
