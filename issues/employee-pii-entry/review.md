# Focused review: employee personal data

Target: the Lomake implementation initially reviewed as a worktree diff from
`c7e830f`, first-pass fixes in `c69542a` and verification fixes in `a343d6d`.
The risk is exposing an identity
code or IBAN to an agent, draft or ordinary terminal screen, or silently
losing data at the save boundary. The primary finder was GPT-6 Astra
(`gpt-6-astra`, call `3fc0d4ad71854a098b25c73ba3c1c130`).

## F1 — Must fix: mask malformed legacy tax cards

Location: `crates/cli/src/employee.rs`, `masked`. A legacy automation import
can put a bank account into the withholding string. The first implementation
serialized that string unchanged. The masked view now emits only a valid
numeric tax card and flags an invalid stored card without repeating its value.
The PTY integration suite also seeds a malformed legacy record and checks the
noninteractive JSON lookup for both raw identifiers.

## F2 — Should fix: keep completed draft fields when cancelling an incomplete edit

Location: `crates/cli/src/employee/form.rs`, `public_changes`. Clearing a
prepared required field and then cancelling discarded its old draft value.
Cancellation now retains the original name, date or confirmer when the
replacement is blank or invalid. The PTY test clears the prepared name,
cancels, and compares the draft bytes before and after.

## F3 — Should fix: reject drafts that target existing claimant facts

Location: `crates/cli/src/employee/form.rs`, `check_draft_facts`. A prepared
change to an established relationship could have been accepted by the draft
command, dimmed by the form and silently consumed on save. Draft preparation
and form opening now reject proposals for facts that must be changed through
`claimant`. The PTY suite checks that the command refuses a correction and
leaves no replacement draft. A separate ledger test verifies that identity
and first facts commit together or not at all.

## Independent verification

Claude Fable (`claude-fable-5-2`, call `6e1254ef28db439fab26d89dea868752`)
traced the three fixes and the terminal/signal lifetime. It found no additional
high-severity fault on a terminal that honours the alternate screen. Both
review calls were logged under the verified receipt
`2026-12-22-llm-review-employee-pii-entry`. The following narrower findings
were checked locally.

### F4 — Reject a misplaced identity code even without its check character

`crates/cli/src/employee/draft.rs`, `sensitive_text`. The first ten characters
can identify the person even without the final check character. Both the draft
JSON test and the wrong-field-then-cancel PTY case now verify refusal without
echoing those characters.

### F5 — Disable terminal echo before opening the home

`crates/cli/src/employee.rs`, `run`. Home resolution and store opening used to
happen before the raw terminal guard. The TTY gate still comes first; the guard
now takes over before home I/O. There is no way for the CLI to prevent the shell
from echoing text before the CLI starts. The guide tells the person to wait for
the form to open.

### F6 — Terminals that ignore the alternate screen

`crates/cli/src/employee/terminal.rs`, `Terminal`, and `terminal/draw.rs`,
`Painter::resize`. A TTY is not proof of an alternate buffer. The application
refuses some known incompatible terminal types and erases from the home cursor
instead of using full-screen clear, which can move the previous display into
history. An emulator or multiplexer configured to ignore alternate-screen mode
remains unsupported. The guide states that the alternate screen must be enabled;
there is no portable runtime assertion for that across the supported terminals.

### F7 — Account for a signal at the save boundary

`crates/cli/src/employee/terminal.rs`, `Terminal::restore`, and `employee.rs`,
`edit`. After restoring the terminal, the code checks its signal flag before
writing. It retains the handlers through the atomic write and, if interrupted
then, reports the actual write result with a cancellation exit status rather
than undoing a committed record or claiming that it did not save.

### F8 — Do not preselect a different person on an unknown id

`crates/cli/src/employee/terminal.rs`, `select_person`. With an unknown id,
Enter now stops unless the user deliberately selects the suggested id or
chooses to create the requested id. The PTY test checks the default and
selects the suggestion explicitly.

### F9 — Do not create a draft for an unchanged missing-information reason

`crates/cli/src/employee/form.rs`, `public_changes`. Inherited reasons are
compared to the record, just like inherited names and payment choices. The
PTY test reopens a wage record with a missing-card reason, cancels and
verifies there is still no draft.

## Scope and simplicity

The form uses the domain's existing identity-code, IBAN, date, withholding
and claimant validation. The save transaction reuses the register's fact
insert path. No new SQLite table, parallel validation for claimant facts,
interactive automation protocol or terminal widget framework was needed.
The PTY test checks rendered positions and bytes, not a second version of the
form state machine. Terminal emulators and session recorders are outside its
coverage; it models a terminal that honours alternate-screen mode.
