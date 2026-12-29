---
created: 2026-12-22
updated: 2026-12-29
type: improvement
status: done
priority: high
provenance: ai-review
source_ref: taskfleet:01mafd208hp7y8j01gnm9gr0xx/review-finding:pr38-6-artifacts
review_source: ai-review
originating_run: 01mafd208hp7y8j01gnm9gr0xx
originating_run_kind: spinoff
assessment_classification: CONFIRMED
assessment_outcome: SPIN_OFF
review_severity: smaller
review_target: 'PR #38 (aggountant doctor)'
lane: home-backup
preparation: ready
closed: 2026-12-29
closed_by: agent
---

# Doctor does not detect missing artifacts referenced by sealed vouchers

## Description

## Problem

`aggountant doctor` checks only whether it can open `artifacts/`. If a backup restore leaves the directory in place but misses its contents, a sealed voucher can reference a missing receipt without any failing or skipped check. The voucher chain verifies the recorded reference, not the presence of the blob. The guide scopes `store.artifacts` to directory access; this is a gap in diagnosis, not a bug in chain verification.

## Evidence

Initialized a synthetic Esimerkki Oy home, attached a fictional receipt and sealed a voucher that referenced it. Removed just the stored blob, leaving its directory intact. The built `doctor --json` returned exit 0 with `store.artifacts=ok`, `ledger.voucher_chain=ok`, and `summary.fail=0`.

## Expected

Add a read-only check for missing artifacts referenced by sealed vouchers so an incomplete restore is visible. An empty artifact directory in a home with no such references is normal. Do not repair or delete anything or expose attachment identifiers in the summary.

## Acceptance Criteria

- [x] `aggountant doctor` checks that every attachment referenced by a sealed voucher is present, without writing to the home or repairing anything.
- [x] Vouchers with no attachment (including a stated missing-receipt reason), homes with an empty artifact store and no references, and older supported voucher forms do not raise false alarms; a reference that cannot be judged is named instead of reported missing.
- [x] The check reports counts (not attachment identifiers) in its summary and names the fix; `doctor --json` lists the affected voucher numbers and any unjudged references.
- [x] Existence is checked by default, with the decision for or against content-hash checking recorded in `result.md` with its cost reason.
- [x] Automated tests cover present, missing, shared and absent references, an unjudged reference, and the read-only guarantee.
- [x] `docs/user/fi` and `docs/user/en` (backup/restore and troubleshooting), `--help`, and `CHANGELOG.md` describe the behaviour.
- [x] Focused review and assessment are stored beside the issue, the gate is green, and `result.md` records the outcome and later-review decisions.

## Resolution

### 2026-12-29T06:30:36Z · @agent

Implemented the read-only ledger.artifact_references check: reports missing attachment files referenced by sealed vouchers with counts and fix guidance, lists affected voucher numbers in doctor --json under artifact_references, and names unjudged references instead of calling them missing. Tests, bilingual guide, help and changelog updated; focused review and assessment are beside the issue; full local CI gate passed.
