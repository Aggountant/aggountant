# Cash wage report employee check review

- Finder: GPT-6 Astra (`gpt-6-astra`), role `finder`, native call `f1133f4fb17d4c21a53b44e31accdbb5`.
- Continuation: same model and thread `01a2d591-1772-70f1-9ba7-cddc138dd54e`, role `continuation`, native call `4a54339642e34d18a7c9765daba2e049`.
- Snapshot: committed diff `9cf5eddf..cc1a91e1` for the finder; the continuation reviewed the full diff `9cf5eddf..2c788206`, including the fix for F1.
- Boundary: the new refusal at `payroll compute`, the name warning, and display-only employee names in new, replacement and cancellation cash report previews, with no change to wage figures, voucher text, approval digest or authority payloads.
- Model assessment receipt: `2027-01-02-llm-review-cash-wage-report-employee-check`, verified through `review-quality.py status`.

The finder asked for the complete git diff after reading the worktree files. That context was supplied in the continuation with the full diff; the continuation confirmed F1 fixed and reported no remaining findings.

## F1 — Must-fix: stored names could echo an identity code

- Severity: must-fix for the privacy rule that the identity code is never shown.
- Location: `crates/cli/src/payroll.rs:93` (compute warning), `crates/process/src/cash_wage.rs:58` (preview/status display helper).
- Claim: both paths emitted `employee.name` verbatim, and stored names are not guaranteed free of identifiers: `employee add` validates the id but persists the name unchanged, and the existing employee view applies `safe_id_output` to protect legacy or imported names. A record whose name contains a personal identity code would therefore print it in the name warning and in cash report previews, correction previews and status.
- Evidence: the finder cited the add/store/read paths and the existing masking in `crates/cli/src/employee.rs`. Local inspection confirmed no name sanitisation existed on the new output paths. Fixed in `2c788206`: the existing display-time redaction moved to `aggountant_model::sensitive` (shared with the employee CLI), `safe_display` is applied to the compute warning's shown name and to `shown_employee_name`, while the raw stored name is still used only for comparison. The regression test `file_wage_cli::stored_name_with_an_identity_code_is_redacted_in_compute_and_preview` covers a stored name containing a HETU in compute output and a cash preview. The continuation checked those locations and the test and confirmed F1 resolved.
- Impact: without the fix, a legacy or imported name containing an identity code could be copied into agent-facing output on the new surfaces.
- Fix: shared `safe_display` at every display point; kept raw names for comparison only. No stored state changes.

## Coverage

The finder and continuation read the committed diff, the new ledger read-only lookup, payroll compute, process preview and correction views, the model redaction helper, tests, help, guide and error catalogue. They did not run builds or tests, as instructed. Local checks ran the focused CLI and process tests and the complete local gate (`scripts/ci-local.sh`, including the user-guide site and practice month); all passed.

## Residual risk

The review was one model with one continuation on a routine focused change; no independent second model was called. The stored-name redaction shares the existing heuristic detector rather than a new identity-code parser, and the continuation did not exercise the commands live.
