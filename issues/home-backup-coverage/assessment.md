# Assessment: company-home backup coverage

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | A pre-send copy can show a stale approval request | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX — applied |
| F2 | The restore checklist did not surface open runs | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX — applied |
| F3 | The register link opened the sending instructions | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX — applied |
| F4 | A stale copy cannot reconstruct a later send | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (document the limit) — applied |

FIX: 4 · FIX (with care): 0 · SPIN-OFF: 0 · DISCUSS: 0 · DROP: 0

- F1: `file_vat.rs` checks authority period status when starting a VAT run,
  not when approving a restored gate. The regression now copies the home
  with the approval gate open and confirms the restored gate and local-only
  status. Both guides explicitly tell the user not to approve it until
  later filing outcomes are resolved.
- F2: `run list --open --help` confirms it shows open gates and interrupted
  runs without writing. Both guides use it to identify work that needs
  investigation and separate it from evidence of delivery.
- F3: The linked section began with instructions for a new report. Both
  guides now point to the existing troubleshooting guidance for a send with
  an uncertain outcome.
- F4: `file-vat status` cannot discover a filing missing from the old copy;
  the test demonstrates the local-only answer. Documented that affected
  filings must stay paused if newer records cannot be restored, until the
  records have been brought up to date. No automatic reconstruction or
  duplicate-prevention feature was added, as specified by this issue.

## Simplicity

The guide reuses existing status and troubleshooting paths, and the test
reuses the scripted VAT adapter and existing status fixture. The copy
procedure stays a single directory copy; no new storage path, CLI command
or restore workflow was introduced.
