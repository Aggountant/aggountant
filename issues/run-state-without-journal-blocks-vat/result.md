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
journal. The refusal now names `process/runs/<run-id>` and tells the owner to
keep the directory as evidence and move it out of `process/runs` (for example to
a backup outside the company home) before trying again. `doctor`'s fix
suggestion gives the same next step, and the `JOURNAL_CORRUPT` row in the
error-code guide (Finnish and English) gives the reason and next step. Once the
directory is moved out of `process/runs`, the commands run again.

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
- **Next step is to move the directory, not a new CLI command:** the message,
  doctor and error-code guide tell the owner to keep it as evidence and move it
  out of `process/runs`. Alternative: add a `run quarantine` command. Reason:
  moving the directory already unblocks every command, and no new write path
  over a corrupt store is needed.

## Verified

- Process unit test `a_run_directory_without_journal_names_itself_and_dotfiles_are_ignored`
  covers lone dotfile, `lease` plus dotfile, and a state file without a journal.
- CLI tests in `file_vat_status_cli` cover `file-vat status`, `file-vat start`
  and `doctor` for a lone `.DS_Store`/lease directory and for a state file
  without a journal, including that the refusal names the directory and next
  step and that `file-vat start` sends nothing.
- The error-table pair and both troubleshooting pages pass the guide checks in
  the final gate.

## Not done

- Recovering the lost journal itself is not automated; the directory is kept as
  evidence and the whole home is restored from backup if the Run must continue.
- A full gate was run once at the end of the three-issue branch.
