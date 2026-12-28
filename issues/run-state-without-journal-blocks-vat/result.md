# Result: a run directory without a journal

A directory under `process/runs` is a Run when its journal `events` directory
exists. Empty directories, and directories holding only `lease` and dotfiles
(entry names starting with `.`, such as `.DS_Store`), are leftovers and are
ignored by `run list`, `file-vat status`, `file-vat start` and `doctor`.

A directory holding any other entry but no journal is still refused with
`JOURNAL_CORRUPT`, so a new VAT filing is still stopped. The program tells a
directory that may belong to a filing from a harmless leftover by its entries:
`lease` and dotfiles are ignorable, but any other file is Run state, because a
partial restore can keep a filing Run's state and outbox while losing its
journal. The refusal now names `process/runs/<run-id>` and tells the owner to keep the
directory as evidence. If a filing may have been sent, the next step is to find
out whether it was accepted (for VAT, check OmaVero) and resolve its outcome
first, or restore the journal; only if none was sent does it say to move the
directory out of `process/runs` (for example to a backup outside the company
home) and try again. `doctor`'s fix suggestion gives the same conditional next
step, and the `JOURNAL_CORRUPT` row in the error-code guide (Finnish and
English) gives the reason and next step. The program itself never moves or
ignores a directory with state, so the guard stays in place until the owner has
settled the filing or moved the directory after establishing nothing was sent.
Once the directory is moved out of `process/runs`, the commands run again.

No changes were made in `crates/process/src/file_vat/{recovery,status}.rs`, so
the concurrent `feature/outbox-fence` branch keeps its changes to those files
small.

## Decisions for later review

- **What counts as a dotfile:** any entry whose name starts with `.`, not a list
  of known operating-system names. Alternative: list `.DS_Store` only. Reason: a
  file manager or other tool can leave any dotfile, and a name list would drift
  by platform.
- **Keep the refusal for every non-dotfile entry:** no workflow is guessed from
  a state file without its journal. Alternative: skip directories whose state
  filenames name another workflow. Reason: without the journal, a partial
  restore of a VAT Run's state cannot be told from an unrelated leftover, and
  the guard exists to stop a second filing whose first outcome is unknown.
- **Next step is conditional, and there is no new CLI command:** the message,
  doctor and error-code guide tell the owner to keep the directory as evidence,
  check whether a filing was sent and resolve it (or restore the journal) before
  moving it out of `process/runs`. Alternative: add a `run quarantine` command
  that records an acknowledgement and removes the guard. Reason: moving the
  directory unblocks every command only when no filing is in doubt, and no new
  write path over a corrupt store is needed.
- **Review fix:** the focused review found that an unconditional "move it out"
  instruction would remove the filing guard before the owner settled whether a
  filing was sent. The error, doctor hint, error-code row and troubleshooting
  page now make the move conditional on checking the authority and resolving
  any uncertain outcome, or restoring the journal first.

## Verified

- Process unit test `a_run_directory_without_journal_names_itself_and_dotfiles_are_ignored`
  covers lone dotfile, `lease` plus dotfile, and a state file without a journal.
- CLI tests in `file_vat_status_cli` cover `file-vat status`, `file-vat start`
  and `doctor` for a lone `.DS_Store`/lease directory and for a state file
  without a journal, including that the refusal names the directory and the
  conditional next step and that `file-vat start` sends nothing.
- Focused review with GPT-6.3 Astra (`review.md`, `assessment.md`) confirmed
  one must-fix finding in the next step; it was fixed and the tests assert the
  conditional wording.
- The error-table pair and both troubleshooting pages passed the guide checks in
  the final local gate.

## Not done

- Recovering the lost journal itself is not automated; the directory is kept as
  evidence and the whole home is restored from backup if the Run must continue.

## Final verification

- Full local gate passed after the review fix: format, Clippy, cargo-deny, stable
  and Rust 1.89 builds and tests, and the bilingual user-guide and site check
  with the practice month.
- Review report and assessment are beside this issue (`review.md`,
  `assessment.md`, `assessment.json`).
