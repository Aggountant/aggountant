---
created: 2026-12-28
updated: 2026-12-28
type: bug
status: fixed
priority: high
preparation: ready
lane: payroll
closed: 2026-12-28
closed_by: agent
---

# Weekly wage: cap weeks by the earnings period and name the partial-week method

## Description

Two defects found in review of the weekly wage lines in `payroll compute`.

The cap on `weeks` comes from the calendar month of `earnings_end`, not from the earnings period. A period 2026-12-28..2026-12-31 with `weeks: "6"` returns 3 000.00 for a weekly wage of 500.00, and a one-day period accepts a whole week.

The guide and the skill do not name the partial-week method (weekly wage × hours worked ÷ agreed hours of that week), nor that an agreement may require another divisor, nor that paid absence must be entered. A caller who gives only the hours actually worked underpays without a warning.

## Acceptance criteria

- [x] The cap follows `earnings_start..=earnings_end`; the two cases above are refused, and a period that touches a week at both ends still accepts what can truly have been earned in it.
- [x] Guide in both languages, help and the `tuntipalkka` skill name the method, the possible other divisor, how paid absence (midweek holiday, sick pay, annual leave) is entered, and in which month a week split over two months is counted.
- [x] A structural mistake in a pay line (a Sunday premium on a weekly line, mixed hourly and weekly fields, missing `weeks`) is refused with `INVALID_HOURLY_PAY` and names the field.
- [x] `weeks: "03"` is refused or normalised; the `payroll` help no longer says hourly only.
- [x] Tests: the shares of a week split over two months sum to the weekly wage; the cap against a short period; weekly wage earned and paid in the same fiscal year; weekly lines without a tax card; unit tests of the weekly calculation in the domain crate.

## Resolution

### 2026-12-28T14:01:22Z · @agent

Weekly week cap follows the earnings period, structural line mistakes refuse with INVALID_HOURLY_PAY, leading-zero weeks are refused, and the guide, help and tuntipalkka skill state the partial-week method and paid absence. Domain and CLI tests and full local CI passed; review findings were fixed. See result.md, review.md and assessment.md.
