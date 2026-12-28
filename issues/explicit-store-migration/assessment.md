# Assessment: explicit store migration

Source: [focused review](review.md). Reviewed snapshots: originally
`b3fcf21..4e5f385` and `b3fcf21..464844f` with the exact diff; final fix
`be19358`. After rebase onto `feature/voucher-model` the same commits are
`d1667aa..7b6b718`, with fixes `98bcacd`, `b8b0729`, `ce972bc`, `17467bb`.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Library refusal paths could checkpoint WAL or create sidecars on an old home | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX (applied `98bcacd`) |
| F2 | Legacy journal-only unresolved submissions were absent from the dry run | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX (applied `b8b0729`) |
| F3 | A pre-created empty fiscal file was refused as needing migration | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | HIGH | FIX (applied `ce972bc`) |

F1 affected a real refusal guarantee: after a crash with committed WAL frames,
a library call could mutate the old home even though it returned
`STORE_MIGRATION_REQUIRED`. The shared private-copy inspection now runs before
the live connection, and the regression snapshots bytes, sizes, timestamps and
sidecar membership around both library calls. F2 left a legacy uncertain
filing invisible to the dry run; the process engine's existing authority
classification now supplies named run-journal rows, tested with both legacy
`MALFORMED`/`HTTP_2xx` journal shapes. F3 broke the explicit fresh-store
exception at initialization; the write-open preflight now allows an empty
file while read-only opens keep their refusal, covered by a unit test.

A later local gate run exposed one consequence of F1's fix: a writer changing
the home during the preflight made ordinary concurrent opens fail with
`Changed`. `17467bb` falls through to the live version check on that race while
keeping read-only live checks; the concurrent tests passed repeatedly. This was
local verification, not a fourth review finding.

No finding was dropped as incorrect or out of scope. No follow-up issue is
needed for these three. Local verification ran the focused tests, the full
workspace tests and Clippy; the review calls are logged under receipt
`2026-12-28-llm-review-explicit-store-migration`.

**Simplicity.** The three fixes reuse existing mechanisms instead of adding
paths: one read-only SQLite inspection shared by doctor and the library, the
process engine's existing `journal_authority_outcome` classification for
unresolved submissions, and the existing fresh-store rule in the preflight.
No new abstraction, retry layer or schema version was added.
