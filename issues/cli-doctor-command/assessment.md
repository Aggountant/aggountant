# Assessment: `aggountant doctor`

Source: [focused review](review.md). Assessed snapshot: `58b27cb`.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | The chart-failure hint omitted the required preview flag | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (applied) |

`home upgrade` requires an explicit mode. The original hint could not be
followed as written. The final hint names the safe preview, and the CLI test
removes the VAT role file, checks the hint and runs the preview without a
change to the fixture. The fix is in `58b27cb`; no follow-up issue is needed.

## Maintainer review of PR #38

| Review point | Classification | Decision and evidence |
|---|---|---|
| 1. Unverifiable fiscal store exits 0; summary omits skips | Confirmed | **Fixed.** Copy, journal and changed-file refusals used to be `warn`; all SQLite inspection failures now fail for fiscal, PII and outbox. Both summaries count skips. Absent PII remains a warning for homes that never had it; a not-yet-created outbox is normal. Existing unreadable copies are not treated as absent. |
| 2. Journalled VAT uncertainty disappears without fiscal | Confirmed | **Fixed.** A synthetic unknown filing stays a warning with “Do not resend” with either corrupt or missing fiscal data; the home still exits 1. A manual entry in verified books still settles the warning. |
| 3. Empty lease directory treated as a Run | Confirmed | **Fixed in discovery.** A refused synthetic reconcile is not listed and does not fail doctor or status. A directory with Run state but no journal is still corrupt. Lease creation is left to the existing `run-lease-before-journal-check` issue. |
| 4. Inventory errors changed behavior for all callers | Confirmed | **Kept fail-closed and documented.** Dangling and non-UTF-8 Run inventory entries fail `run list`, VAT status and dispatch, with no attempt in the delivery outbox. A readable Run entry with a corrupt journal still appears as an error in `run list`. |
| 5. Duplicate filing classification, diagnostic copy, SQLite placement | Confirmed | **Consolidated and documented.** The guard and doctor use the same unresolved dispatch classifier and stored-filing threshold; the guard can exempt only its own interrupted dispatch. Kept the read-only SQLite opener where it is; see the result. |
| 6a. `run-payroll` outcomes not counted | Confirmed, test only | **Drop for now.** `run-payroll` cannot dispatch through a supported live CLI route. Its scripted outcomes are not evidence of a real filing; live Incomes Register runs use separate workflows. |
| 6b. Temporary snapshot survives SIGINT | Confirmed | **Spin off:** `immoderately-lacking-hall`. Reproduced on the built binary; cleanup needs cancellation handling without writing to the home. |
| 6c. User guide omits check IDs and statuses | Confirmed | **Fixed** in both languages. `skipped` records a dependency failure without double-counting it as a failure. The command remains offline, read-only and has no `--fix`. |
| 6d. Artifact check does not detect missing blobs | Confirmed | **Spin off:** `markedly-earsplitting-foot`. Reproduced by removing a blob referenced by a sealed voucher; the guide now says that the present check only tests directory access. |

**Simplicity.** Run discovery owns the journal-presence rule; the callers
still choose how to report corrupt journals. VAT code shares journal
classification and the filing-count threshold without a new reader trait.
Doctor's unavailable-books fallback is intentionally not used by dispatch,
where an unreadable journal or fiscal store must stop the send. No automatic
repair, retries, or new storage mode were added.

## Assessment of the follow-up diff

Source: [focused review](review-pr-38-follow-up.md). Assessed fix: `53e0cc9`.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Run state with a missing journal is hidden | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX (applied) |
| F2 | A dangling process ancestor bypasses the root check | CONFIRMED | RARE | NEUTRAL | NONE | HIGH | DROP (rare, no readability gain) |

F1 covers both a partial restore with a possibly accepted VAT filing and a
wage proposal whose state was written just before its first event. The final
presence rule retains both, shares the check with `open_journal`, and does not
introduce a workflow-specific filename list. F2 predates this change and a
new Run cannot be created while its parent directory is unreachable; no
additional intake was filed.
