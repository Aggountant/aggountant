# Result

Implemented slice 1 of the year-end document: `close-year document show`
reads ordinary close input from stdin or an open run with `--run-id`, writes one
private self-contained HTML draft outside the company home, and returns its
path, year, revision (0 until the interview slice), stable keys, numbered
missing points and next action. Nothing in the books, a run or the archive is
written.

The domain view (`crates/domain/src/year_document.rs` and `render.rs`) turns
`Statements` into policy-ordered PMA rows with one display conversion for
expenses (including reversals, without flipping signed net rows), keeps the
comparison kind and actual period labels, splits the known maturity parts of
both years and aligns their union, and names unresolved totals instead of
defaulting them to current. It generates the plain-language result and position
sentences from the figures by rules; debt is `BS-LD` with other funding
categories separate, and an uncomputed tax is never described as zero tax. The
renderer is XML-compatible HTML with inline CSS, no script or network use, no
signature or audit lines, notes marked as not yet available, and repeated
Luonnos on every printed page. The process adapter uses the preview projection
before start, the run's saved input and projection at early gates, and the
saved statements snapshot with a freshness check after `compute-statements`; the
run path also includes current close blockers. Known warnings are shown in
Finnish in the draft, with the raw warning list kept in the JSON view.

## Verified

- `scripts/ci-local.sh` green on stable and MSRV, including fmt, clippy,
  cargo-deny, workspace tests and the user guide check (site build and practice
  month).
- Domain unit tests transcribe both prototype examples independently: short
  turnover 80,000.00, tax −12,072.00, result 48,288.00 (prior 14,000.00), total
  78,460.00, equity 74,788.00; long turnover 1,124,612.75, result −87,869.29
  (prior −9,996.05), total 469,532.87, equity −41,427.39; bank loan
  142,000.00 / 36,000.00 (prior 178,000.00 / 36,000.00); unresolved loan
  receivable 8,000.00 / 12,000.00 flagged by name. Also covers expense signs,
  prior-only zero counterparts, non-calendar dates, loss, negative equity, no
  revenue, first year, zero tax and uncomputed tax.
- Process tests show the home unchanged before start and at gates, missing and
  invalid comparisons, unavailable statements with the missing opening position
  named, a rejected run's successor, a pending intake arising after start, and
  both example fixtures. CLI tests check the JSON contract, human output, help,
  the private draft path outside the home and the `--run-id` path.
- Both drafts were opened in Chromium at 390 and 1440 px (no sideways scroll)
  and printed to A4; the pages and repeated Luonnos marks were inspected and the
  overlapping print mark and split statement table found first were fixed. The
  two rendered HTML files and all A4 pages as AVIF are under `attachments/`.
- Focused GPT-6.3 Astra review (`llm-review` finder call
  `10bda988dbde4256ad645b30dd1207a6`): four confirmed findings, all fixed in
  `b400ee85` with tests. Report and assessment are `review.md`,
  `assessment.md` and `assessment.json` beside this issue. Model-performance
  receipt: `2026-12-29-llm-review-year-end-document-draft`.

## Not in this slice

Notes (the question catalogue and answer file), maturity schedule input, the
board proposal and signers, approval, the finished signing copy, export, the
separate books list, and signing/file transfer are outside slice 1; the draft
says plainly that it is incomplete.

## Decisions for later review

- **Full PMA rows for both examples until class is known.** Slice 1 has no
  interview, so it does not infer micro or small class from figures; the short
  example therefore shows the full row layout rather than the prototype's
  condensed micro layout. Slice 2's catalogue will determine the class and can
  switch to `abridged_micro()` while keeping the same visible IDs rule.
- **Draft file location.** The draft is written atomically to a private
  `aggountant-drafts/<hash>/draft-<year>-r<revision>.html` directory under the
  OS temp directory, keyed by the home path without naming it in the file, so
  `document show` leaves the whole company home unchanged as the brief asks.
  The approved signing copy belongs in the durable package in slice 3.
- **Unresolved maturity detection.** Chart-derived rows with a long-term
  account mapping or explicitly current accounts are treated as established;
  `BS-A-BII4` needs a schedule because the bundled chart maps loan receivables
  only to the generic `1710` and has no long-term account for them. Entered
  comparisons flag every non-zero maturity-scope row because `entered` rows
  carry no maturity evidence. Slice 2's maturity schedule and the checked
  opening projection will resolve these.
- **Missing company facts are named, not guessed.** The company name, Business
  ID, registered office and officeholders belong to the versioned year file in
  slice 2; the slice 1 draft shows that they are missing.
- **No revision counter yet.** `revision` is 0 until slice 2 stores the
  interview year file; the field is present so the contract is stable.
- **Position and tax wording after review.** Debt is read from `BS-LD` and
  appropriations/provisions are described as separate funding; an uncomputed
  tax produces "Tuloveroa ei ole vielä laskettu." rather than "eikä tuloveroa
  ollut". Both choices are tested; no page arithmetic was added.
