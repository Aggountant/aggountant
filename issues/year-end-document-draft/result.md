# Result

Implemented slice 1 of the year-end document: `close-year document show`
reads ordinary close input from stdin or an open run with `--run-id`, writes one
private self-contained HTML draft to the file `--output` names (or to stdout),
and returns the year, revision (0 until the interview slice), stable keys,
numbered points and next action. Nothing in the books, a run or the archive is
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

## Second round: the look and words of the chosen direction

The first version was reopened because its figures were right but the owner
could not read it. What changed:

- `layout.rs` places the statement rows as headings, indented parts and totals;
  it only places rows and never adds them up. Debts are grouped as long-term and
  short-term when every part's due date is known, with totals taken from the
  statement projection.
- `explain.rs` holds one fixed sentence per main row. A test walks every main
  row of the layout, so a new row without a sentence fails.
- The top of the draft counts and names everything left before signing, and
  says separately how many remarks there are to check.
- Blockers and warnings have an owner's wording beside the machine message. A
  test searches the visible text for row IDs and codes.
- A row whose due dates are unknown is asked about only for the year in which
  they are unknown.
- Print leaves out the link words. `--output` writes a new private file as the
  report commands do; the directory under the system's temporary files is gone.

### What I saw using it

I followed the guide and the program's own messages with the built program and
an invented company home for 2025.

- With months still open the draft came out and listed 11 things to do, among
  them "Kauden 1–3/2025 kirjanpito on kesken".
- After closing the twelve months, an accrual of 300.00 gave a result of
  36 200,00 € and debts of 12 300,00 €.
- Changing the accrual to 450.00 and using the same file name was refused with
  `OUTPUT_EXISTS` and the old file stayed as it was. With a new name the result
  was 36 050,00 € and the debts 12 450,00 €; only figures that depend on the
  accrual differed between the two files.
- The amount `45x,00` was refused with `INVALID_INPUT` naming the line and
  column, and no file appeared. A missing directory gave `OUTPUT_WRITE_ERROR`.
- Files had mode 0600, and a checksum over the whole home was the same before
  and after every draft.
- An unknown run ID gives an old, unclear "state unreadable" message. It is not
  part of this change and was left.
- Twelve missing monthly VAT returns are listed as twelve periods, which is
  long but correct.

Both examples were rendered again from the final code and each image compared
with the prototype at 390 and 1440 px and on A4 (4 and 6 pages): no sideways
scroll, no table split over a page, and the draft mark on every page. The short
example shows more rows than the prototype, because the condensed micro layout
needs the company class from slice 2.

### Checks

- Focused GPT-6.3 Astra review (finder call
  `9b15046363924d41a97523db66267574`): six findings, four confirmed and fixed in
  `45998006`, two dropped with reasons. See the second round in `review.md` and
  `assessment.md`. The trial's drafts, the refused
  file name and the wrong amount were repeated after these fixes with the same
  figures. Model-performance receipt:
  `2026-12-29-llm-review-year-end-draft-chosen-direction`.
- `scripts/ci-local.sh` green on the final code, including the user guide
  check.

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
- **`output` replaces `path` in the JSON.** The report commands use that name,
  and nothing released reads the old one. Keeping both would state one thing
  twice.
- **Without `--output` the HTML goes to stdout,** as `report statements` does.
  The alternative, a default file, would again put it where nobody looks.
- **A group with a single part shows no separate total** when both figures are
  the same; the sentence then sits under the heading. The prototype does this,
  and a repeated figure tells the owner nothing. Groups with several parts
  always show their total, also nested ones the prototype skipped.
- **The decree's row names are kept** ("Osake-, osuus- tai muu vastaava
  pääoma" rather than the prototype's "Osakepääoma"), because names belong to
  the statutory layout.
- **Row sentences do not state the change between years as a figure.** The
  statements do not hold that figure; the sentence says more or less than the
  previous year instead.
- **The notes are one point,** not one per note. Which notes a company needs is
  decided by slice 2's catalogue, and guessing a number would be dishonest.
- **Remarks are counted separately from the points.** A remark may need no
  action, so adding it to the count would overstate what is missing.
- **An uncomputed income tax and account-based due dates are points marked
  "Tarkista".** The owner has to confirm them before signing even though a
  figure exists.
