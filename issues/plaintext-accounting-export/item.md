---
created: 2026-12-02
updated: 2026-12-06
type: feature
status: done
priority: normal
closed: 2026-12-03
closed_by: claude-opus-5-5
commits:
- hash: f995af3
  summary: 'export journal: sealed vouchers as an hledger journal'
- hash: 24e35f58f039a8571c67af6e89d993d05521c319
  summary: 'docs: warn against joining separate journal exports'
- hash: 9d79957399f1b8ff0ba2a8fe95da869d77b028c4
  summary: 'issues: close plaintext-accounting-export with result, review and assessment'
- hash: cce1cd723bf16be34452e28fd43714fd2182e589
  summary: 'export journal: sealed vouchers as an hledger journal'
---

# Plain text accounting export of sealed vouchers (hledger/Beancount)

## Problem

The books live in `fiscal.sqlite`, and the only machine-readable output is the
JSON of commands and reports (for example `report statements` in JSON). A user who
wants to look at, query or keep the ledger with general-purpose tools has no
export. Plain text accounting formats (hledger/ledger journal, Beancount) are
the common interchange for that, and their tools give balances, registers and
ad hoc queries for free.

Requested by a prospective user after the month demo was shared.

## Proposal

A read-only export of sealed vouchers to a plain text accounting journal:

- source is sealed vouchers only; drafts, previews and unsealed state are
  never exported, so the export cannot disagree with the sealed chain;
- one transaction per voucher, with the voucher number, date, description and
  postings (account number and name), amounts in EUR;
- VAT codes and the voucher's chain hash carried as metadata/tags, so a reader
  can tie a transaction back to the sealed voucher;
- period selection (`--period`, `--fiscal-year`), output to stdout or a file;
- an opening-balance transaction when the range starts after the first period.

Which format first (hledger journal or Beancount) is open. hledger's journal
is closer to the voucher model; Beancount is stricter about account
declarations and would need the chart of accounts emitted as `open`
directives.

## Acceptance Criteria

- [ ] `aggountant export` (name open) writes a journal for a chosen range from
      sealed vouchers only
- [ ] the exported journal's account balances equal `report statements` for
      the same range, checked by a test that runs the target tool (or a
      parser) on the output
- [ ] the export is read-only: it writes nothing to the company home
- [ ] user guide documents the command and its limits

## Resolution

### 2026-12-03T17:04:54Z · @claude-opus-5-5

Implemented as `export journal` (hledger). See result.md, review.md and assessment.md.
