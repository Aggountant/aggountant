# Review: year-end document draft

Finder: `gpt-6-astra` (GPT-6.3 Astra), role `finder`, native call ID
`10bda988dbde4256ad645b30dd1207a6`, wrapped by
`review-quality.py call`. No verifier was called: this is a routine
implementation change with local evidence and tests sufficient to settle every
candidate. Snapshot reviewed: `d4b555d2..17f0c2b1` in the slice worktree; the
confirmed findings were fixed in `b400ee85`.

The risk is a misleading or unsafely rounded draft of real bookkeeping figures,
not a seal or an external filing: the command is read-only, changes no book,
run or archive, and has no finished-document path yet. The finder was asked for
concrete candidates only, with the invariant, evidence, realistic failure,
refutation check and smallest fix, and was told that "No findings." is valid.

## Confirmed findings

### F1 — Uncomputed income tax is described as zero tax (must-fix)

Location: `crates/domain/src/year_document.rs`, summary sentence rules.

Claim: a profitable draft with no tax row and `income_tax = NotComputed` (or
missing) said "eikä tuloveroa ollut", presenting an uncomputed tax as zero.

Local evidence: confirmed in the old `build_summary`, which derived `tax` as
zero from a missing `IS-13` without checking `statements.income_tax`; the
process adapter produces `NotComputed` for manual tax and unanswered tax
questions. Fixed by distinguishing a computed zero tax from an uncomputed tax:
the draft now says "Tuloveroa ei ole vielä laskettu." when the status is not a
computed zero tax. Tests cover both computed zero tax and `NotComputed`.

### F2 — The position summary counts appropriations as debt (must-fix)

Location: `crates/domain/src/year_document.rs`, `build_summary` position text.

Claim: liabilities were computed as total funding minus equity and called
"velkaa", so accumulated appropriations (`BS-LB`) and provisions (`BS-LC`) were
reported as debt.

Local evidence: confirmed in the old formula and in the existing PMA fixture
that has funding 13,460.00, equity 8,060.00, appropriations 400.00 and debt
5,000.00. Fixed by taking debt from `BS-LD` and describing other funding
separately when it is non-zero. A test with `BS-LB` 400.00 and `BS-LD`
5,000.00 asserts that 5,400.00 is not called debt.

### F3 — Run-based drafts omit newly arising close blockers (must-fix)

Location: `crates/process/src/close_year.rs::document_show_from_run`.

Claim: the run-based path initialized an empty blocker list and checked only
comparison availability and statement freshness, so a pending intake item or
open obligation arising after start was omitted from `--run-id` drafts.

Local evidence: confirmed in the old method, which never called
`close_year_blockers`; a pending intake does not change statement figures, so
the freshness check cannot catch it. Fixed by collecting the existing read-only
close blockers for the run's fiscal year before adding comparison and snapshot
blockers. A test records a pending intake after start and checks the numbered
point and blocker.

### F4 — Summary navigation links have no targets (should-fix)

Location: `crates/domain/src/year_document/render.rs` and
`crates/domain/src/year_document.rs` summary anchors.

Claim: summary links target `#tulos` and `#tase`, but statement sections had no
matching IDs, so clicking them did nothing.

Local evidence: confirmed in the old renderer, which emitted row IDs but no
section IDs. Fixed by giving the income statement section `id="tulos"`, the
assets section `id="tase"` and the funding section `id="tase-vastattavaa"`. A
test asserts the targets exist.

## Dropped candidates

None. The finder returned four candidates and all four survived local checks.

## Context request

The finder asked for `git diff --no-ext-diff d4b555d2..17f0c2b1` and
`git status --short`. The worktree had one committed slice commit and a clean
tree; local inspection of the cited files and the focused tests in the follow-up
commit settled every claim, so no second call was needed.

## Coverage

Read: the full slice diff, `crates/domain/src/year_document.rs`,
`crates/domain/src/year_document/render.rs`,
`crates/domain/src/year_document/tests.rs`, the new process and CLI paths,
`crates/domain/src/statements/pma.rs`, the PMA data, and the updated guide,
help, error catalogue, skill and changelog. Checked: displayed example drafts at
390 and 1440 px, printed A4 pages of both examples (AVIF images beside the
issue), the domain unit tests, the process adapter tests, the CLI test, and the
error-catalogue parser tests. Not covered: real browser printing beyond
Chromium, screen readers, and the interview/notes slice that is explicitly
outside this slice.
