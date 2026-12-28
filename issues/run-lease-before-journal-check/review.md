# Focused review: incomplete run directories

Finder: `gpt-6-astra` (GPT-6.3 Astra), call `0aaea5408b8849ac9fdf569df2f43a8b`, snapshot `2ce7ef07..d5e5070d`. A continuation on the same thread with the full committed diff, call `43e5c7f7cdbc40d7819c21d1226930d0`, confirmed F1 and proposed no additional defects. The fix for F1 is in `c4a43a41`. No independent verifier was called: the single finding was confirmed locally against the dispatch code and fixed, leaving no material uncertainty.

Risk: the change touches the guard that stops a second VAT filing when an earlier outcome is unknown, and the run directory lifecycle. The review checked those boundaries against `unresolved_filing`, `file_vat_filing_runs` and the replacement outbox key.

## F1: Recovery instruction removes the filing guard before resolving uncertainty

**Severity:** must-fix, high confidence. **Confirmed.**

**Location:** `crates/process/src/lib.rs:1377-1379` and `crates/cli/src/doctor.rs:332` at snapshot `d5e5070d`; the same instruction appeared in the error-code guide and troubleshooting page.

**Claim:** The missing-journal refusal and the doctor hint unconditionally told the owner to keep the directory as evidence and move it out of `process/runs`. Moving it removes the directory from `file_vat_filing_runs`, so the unresolved-filing guard no longer sees a possibly dispatched filing. Replacement outbox keys include the payload hash (the filing replaced and the request sent), so a different replacement payload does not necessarily meet the old unresolved outbox entry.

**Evidence:** `crates/process/src/file_vat/recovery.rs`'s `unresolved_filing` iterates the runs returned by `file_vat_filing_runs(period)`, which comes from `self.list()`; once the directory is moved out, that Run is not considered. `FileVatState::filing_outbox_key` in `crates/process/src/file_vat.rs` keys replacements by `replaces-<n>` and the first 16 characters of the filing hash. Only the troubleshooting page mentioned checking OmaVero, and only after telling the reader to move the directory.

**Impact:** Following the refusal's own next step could allow a new replacement filing to be dispatched while an earlier filing's outcome is still unknown, the exact duplicate-filing boundary the guard protects.

**Fix (applied in `c4a43a41`):** The error, doctor fix suggestion, both error-code rows and both troubleshooting pages now keep the directory as evidence and make the move conditional: if a filing may have been sent, check whether it was accepted (for VAT, in OmaVero) and resolve its outcome first, or restore the journal; only if none was sent is the directory moved out of `process/runs` and the command retried. Tests assert the conditional wording as well as the directory and evidence guidance. The program itself never ignores a non-dotfile state directory.

## Dropped candidates

None: the finder proposed only F1, and the continuation added no candidates.

## Coverage and limits

The three issue specifications, the complete committed diff, the dispatch guard and recovery code, run discovery, the lease helper and the doctor checks were read and checked locally. The full local gate passed after the fix: fmt, clippy, cargo-deny, stable and MSRV builds and tests, the bilingual user-guide and site check, and the practice month. The targeted process test and the CLI tests covering `file-vat status`, `file-vat start` and `doctor` also passed. Live authorities, macOS and real credentials were not exercised; none is needed for these local store changes.
