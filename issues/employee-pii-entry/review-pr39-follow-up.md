# Focused review: PR #39 follow-up

Target: `0f44750..1ccd561` for the finder (the `wage` test fixture and help spelling were corrected during the call); `0f44750..928329f` for verification. The boundary is accidental disclosure of personal data in ordinary output or draft fields and preservation of old payee records. The terminal is not an authorization boundary.

Finder: GPT-6 Astra (`gpt-6-astra`, call `f14c53c9d47144c2a70a97240445a71a`). One initial invocation did not start a provider call because the prompt file was absent; the corrected invocation returned.

## F1 — Must fix: mask a grouped foreign IBAN after a label

`crates/cli/src/employee/draft.rs`, `has_iban`. The first compatibility fix normalized the whole text, merging a leading label into the account. Its other tokenization examined individual groups, not the valid account they formed. A synthetic labelled legacy id with a grouped foreign account appeared unchanged in `employee list`. The repair checks grouped spans at word boundaries without requiring an arbitrary substring checksum scan; the same regression exercises draft/show redaction. Likewise a checksum-valid identity code with a space as its marker is found between adjacent words. Ordinary resembling ids remain usable and discoverable.

## Dropped candidates

- F2: restoring the original `run-payroll` summary removes effect-code text compared to the unmerged PR, but does not regress `main`. It is explicitly requested removal of unrelated behavior. The JSON run view and effect errors are unchanged.

## Independent verification

Claude Fable (`claude-fable-5-2`, call `66beca0bde554f22b9734a5579df388d`) verified the grouped-account repair, output routing, terminal guard and existing SQLite lock safety. It did not find another must-fix. The following narrower findings were checked and addressed in `3dc2123`:

### F3 — Account grouping with underscores

`crates/cli/src/employee/draft.rs`, `compact` and `has_iban_at_word`. Underscores are allowed in ids but previously ended the account candidate, so a grouped checksum-valid account could pass both detectors. The two paths now share separator recognition. The PTY suite covers rejection for a new id and masked output for a stored id.

### F4 — Document the stricter `add` rule for new ids

`crates/cli/src/employee.rs`, `run`. New automation-created ids must pass the same validator as a new form id. The changelog now distinguishes this from unchanged replacement behavior and master-data value validation.

### F5 — Document that payroll still uses the original id

`crates/process/src/run_payroll.rs`, effect and voucher keys. Payroll and vouchers still use legacy ids verbatim. Bilingual guidance now distinguishes masked employee output from these records. The scripted-broker smoke test confirmed that both old-id types can complete; it did not send any real payment or filing.

### F6 — Make the owner-only file-mode requirement explicit

`crates/ledger/src/store/sqlite_pii.rs`, `restrict_permissions`. An open fails if its files cannot be made owner-only, rather than silently accepting broader modes. The error now names the ownership and filesystem requirements, and a successful chmod is checked to have taken effect. The normal Unix path passed with new files and pre-existing loose modes; an unsupported filesystem was not mounted or tested.

Both calls were recorded and verified under receipt `2026-12-22-llm-review-employee-pii-pr39-follow-up`.
