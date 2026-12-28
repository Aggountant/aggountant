---
created: 2026-12-28
updated: 2026-12-28
type: improvement
status: done
priority: high
related: ['@ci-faster-runs']
preparation: ready
lane: ci
closed: 2026-12-28
closed_by: agent
---

# A missing macOS runner blocks every merge

## Description

The required check `ci` waits for the macOS test job. When GitHub has no macOS runner to give, that job waits 15 minutes and ends as cancelled without a single step, `ci` fails, and no pull request can merge, although every test that ran is green. On one afternoon this happened to four runs in a row.

## Acceptance criteria

- [x] The macOS tests run on every pull request that changes code and on `main`, and show their result.
- [x] `ci` does not depend on them.
- [x] The contributor documentation says how to read a red macOS job: without steps it is a missing runner, with steps it is a defect to fix before the merge.
