---
created: 2026-12-28
updated: 2027-01-02
type: bug
reporter: akonan
status: fixed
priority: normal
lane: vat-filing
lane_seq: 20
collision: [crates/process/src/file_vat.rs]
preparation: ready
closed: 2027-01-02
closed_by: agent
---

# run show does not tell a definitive pre-send VAT refusal from a failed status read

_Source: review of PR #37, 2026-12-28_

## Description

After the check that runs right before a VAT return is sent refuses, `run show` gives the same answer whether the refusal was a failed status read (retry the same approval) or a definitive one (the run must be rejected). Verified on `main` at `0e35d95`.

Esimerkki Oy (1234567-1), period 2026-11: the fresh read shows the period as `Filed`, so `file-vat approve-filing --run-id fv-0000-synthetic --answer approve` is refused with `VAT_FILING_NOT_FILEABLE` and nothing is sent. Afterwards:

```
$ aggountant run show --run-id fv-0000-synthetic --json
status:       needs_attention
message:      This run recorded approval but has not attempted to send. Approve again only if the preview is still current and there is no earlier filing to resolve. …
next_command: aggountant file-vat approve-filing --run-id fv-0000-synthetic --answer '<approve|reject>'
(the three fields of the JSON, other fields left out)
```

The same text follows a timed-out read and `VAT_REPLACEMENT_BASE_CHANGED`, and according to the review also `PERIOD_TRANSITION_CONFLICT`. The reason exists only in the one-off error of the refused command, so an agent that picks the run up later cannot tell "retry" from "must reject". Approving again is refused again, so nothing can be sent by mistake.

## Where

- `crates/process/src/lib.rs:429-444` (`Fold::next`): one message for every run with an approved but unsent filing.
- `crates/process/src/file_vat.rs:2312-2384` (`check_authority_before_filing`): the refusal is returned as an error and nothing about it is recorded on the run.

## Impact

Message only; figures unaffected and no path sends twice. The cost is a wasted approval round trip, or a run left open because its next step is unclear.

## Suggested fix

Record the refusal's code on the run (a journal event beside the approval) and let `next` say which of the two it was: "retry the approval when the status read is available" or "reject this run", with the matching single command instead of `'<approve|reject>'`.

## Untested recovery paths

The review names two paths that work when driven by hand and have no test:

- reject the refused run, start a new `file-vat replace`, approve it (after a drift refusal);
- approve the same run again once the authority's status matches the preview again.

`an_approved_replacement_stops_if_the_authority_no_longer_confirms_the_preview` (`crates/cli/tests/it/file_vat_cli.rs:1093`) stops at the refusal.

## Acceptance criteria

- [x] `run show` after a definitive refusal says the run must be rejected and gives the reject command; after a failed read it says to retry.
- [x] A test covers reject, new `replace`, approve after a drift refusal.
- [x] A test covers approving the same run again once the status matches the preview.
