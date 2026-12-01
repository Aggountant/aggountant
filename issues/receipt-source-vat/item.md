---
created: 2026-11-11
updated: 2026-12-01
type: feature
reporter: jari
status: done
priority: normal
preparation: ready
lane: capture
lane_seq: 1
collision: [crates/process, skills/capture-receipt]
closed: 2026-12-01
closed_by: agent
---

# Capture a receipt with the invoice's own VAT figures

## Description

aggountant computes VAT from the net amount and rate. A supplier invoice can
differ by a cent because of line-level rounding, for example a VAT total of
25.51 instead of 25.50, and then the voucher no longer matches the invoice.

Let capture accept either invoice lines with rates or the invoice's own net /
VAT / gross totals, validate that they add up within permitted rounding, and
seal one voucher with the invoice's figures without splitting the invoice.

## Acceptance Criteria

- [x] A receipt with source totals that differ from recomputed VAT within rounding seals with the source figures.
- [x] Totals outside the permitted rounding are rejected with the difference shown.
- [x] One receipt with several lines, each with its own account and VAT treatment, seals as one voucher with one attachment (conductor comment, case 1).
- [x] The VAT return of a multi-line voucher equals that of the same lines sealed as separate receipts.

## Comments

### 2026-12-01T20:47:58Z · @conductor

Production report 2026-12-01 (anonymized) confirms both halves of this issue: (1) a supplier invoice with goods at 25.5 % and an invoicing fee at 0 % had to be recorded as two receipts with different natural keys and the same attachment, because `capture-receipt record` takes one amount and one VAT treatment; expected one voucher with several lines, each with its own account and VAT treatment. (2) VAT derived from the gross amount gave 10.74 where the invoice states 10.75 (supplier rounds per line); expected an optional invoice VAT amount used when within rounding tolerance of the derived figure. Moved ahead of month-batch-approval in the capture lane (after receipt-missing-attachment-silent).

## Resolution

### 2026-12-01T21:46:21Z · @agent

Implemented: multi-line receipts and invoice VAT figures within one cent (Verohallinto VH/3634/00.01.00/2023 ch. 5.1.10). See result.md, review.md, assessment.md.
