# Result: complete a payee in your own terminal

An agent can prepare `employee draft <id> --json` from known, non-secret facts
and hand over its `employee edit <id>` command. Lomake takes the identity code
and, if needed, the IBAN on the alternate screen. The person confirms the first
claimant facts as part of saving; later changes use `claimant`. `employee show`
is masked in both output formats; explicit reveal is temporary. The terminal
check helps avoid accidental disclosure to an agent, not access by a program
running as the same user. The register is unencrypted and its Unix database
files are owner-only. Stdin `employee add` remains available to automation.
Esc or Ctrl-C keeps valid non-secret draft changes without saving the register.

Travel-only payees can omit both payment details. Wage payees can record why a
detail is not yet available. Payroll parks before approval if either is absent,
and before a new voucher if a required detail was removed while approval waited.
`file-wage` travel reporting works without either detail.

## Verification

- `scripts/ci-local.sh` passed: fmt, clippy, cargo-deny, stable and Rust 1.89.0
  builds and tests, and the bilingual guide/site/practice-month checks.
- The CLI test drives a real PTY in Finnish and English at 80 and 40 columns.
  It checks the fixed frame, field labels and keys during choices, invalid
  input, paste, reveal and hide; only a terminal resize moves them. It also
  checks terminal-mode restoration, unread input, signal cancellation, masked
  lookup, stale-draft refusal and first-fact persistence. The PR #39 follow-up
  adds the `TERM` gate, a timed reveal, more cancellation signals, Finnish IBAN
  length, and old-id replacement, draft, display and edit cases.
- An isolated tmux smoke test verified an actual alternate buffer, Ctrl-O and
  hiding after 20 seconds. Native macOS terminals, screen readers and session
  recorders were not tested. No live authority filing was performed. The
  older-reader refusal was checked against its record schema, not by running
  an old binary.
- The follow-up also verified owner-only SQLite and sidecar modes, the payroll
  preview for legacy ids, the missing-account guard after voucher recording,
  and all terminal and draft error explanations in both languages. A separate
  scripted-broker smoke test ran two synthetic legacy ids through completion and
  verified both vouchers and both year-to-date totals.
- The focused privacy review and its evidence-based assessment are in
  [review.md](review.md) and [assessment.md](assessment.md). The reviewer
  receipt was verified. The prototypes were removed in the implementation commit.
  The [PR follow-up review](review-pr39-follow-up.md) independently checked the
  privacy and compatibility changes; its receipt was also verified.

## After `run-payroll` was retired

This result was written while `run-payroll` could still complete. `run-payroll`
now refuses with `PAYROLL_RATES`, so a user cannot currently reach the refusal
for a missing IBAN or tax card that the issue describes. The payroll preview, the missing-account guard after voucher
recording and the scripted run to completion mentioned above were checked at the
time and are gone or now expect that refusal. The missing-detail checks remain
in the code before computing and before sealing, and a unit test covers them
directly, so they apply if the command is taken into use again.

## Decisions for later review

- Drafts are private, locally gitignored files under `intake/employee-drafts`,
  not another PII table. Employee and first claimant facts commit in one SQLite
  transaction; the draft is discarded afterwards. If draft cleanup fails, the
  result says that it is still present. There is no cross-file transaction.
- The existing employee JSON remains readable. Missing IBAN or tax card is
  encoded as `null`. The payment declaration is optional on read but present
  in **every** form-saved record. Older readers reject that field even when
  both payment details are present. No SQLite schema version was added.
- The form requires an enabled alternate screen and room for the card. It
  refuses known incompatible terminal types and asks for a resize when the
  window is too small; it does not switch into an ordinary-screen input form.
  Screen sharing and session recording can still capture values you reveal.
- The first relationship and part-owner assertion can share one effective date
  and one named confirmer. They have no workplace municipality and pass the
  same domain preparation and ledger insert as `claimant` in the same
  transaction as the employee. Existing facts are locked in the form.
- Stored ids stay usable as-is. The list prints ordinary legacy ids, even if
  they now fail new-id validation. It redacts recognised checksum-valid
  identity codes and IBANs, as well as unsafe display characters. The alternate-screen
  picker lets the person find a hidden legacy id without putting it into the
  shell command or captured list output. This is not a migration of historical
  ids: payroll and vouchers still use the stored ids as keys.
- On Unix, opening the register fails if its files cannot be restricted to the
  owner. Silently accepting broader modes would undo this file protection;
  the error names the filesystem and ownership requirements.
- The draft cannot hold an identity-code or IBAN field. Normalizing separators
  improves the best-effort free-text check, but does not make it an exhaustive
  personal-data detector. The stricter form check for Finnish IBAN length is
  not part of SQLite decoding.
- A wage payee's required inputs belong in the payroll preflight and its
  rechecks before writing a voucher or paying, not in generic payee upsert.
  The form's missing-detail reasons support deliberate partial setup; they
  do not authorize a payment. Checking whether a travel-only declaration
  should block a later wage intent also belongs at the payroll boundary, not
  in this change to data entry.
- Employee drafts keep a 0600 atomic temporary file and an atomic gitignore
  replacement. The expense-claim draft implementation uses a fixed temporary
  name, different permissions and an append-only ignore-file update; sharing
  it would mean changing both flows and their error/permission contracts.
- Crossterm handles keys, paste and resize notifications; raw-mode restore and
  input flush use the inherited terminal descriptor. No fallback input is taken
  from a controlling terminal. Cleanup is best effort on panic unwind and the
  explicitly handled signals; it does not promise recovery from hard stops or
  synchronous process faults.

## Closed terminal

Closing the terminal window left `employee edit` and `employee show --reveal`
running at full load, and SIGTERM did not end them. Crossterm 0.29 retries a
read that returns end-of-file without leaving its loop, so the form's own signal
check never ran. The form now waits for input itself, treats a closed terminal
as SIGHUP and lets Crossterm read only while the terminal is open. The PTY test
closes the terminal on all three screens and fails on the earlier binary.
