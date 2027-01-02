# complete-manual repeat outcome and evidence reference

`file-vat complete-manual` now says when a repeat of an already recorded filing
supplied a different `--remote-status-evidence-ref` and that new reference was
not stored. The completion carries an optional `notice` field naming the new
reference and what the recorded filing keeps, and the human text line appends
the same notice. `outcome` stays `already_recorded` and the recorded filing is
still immutable.

The guide in English and Finnish (`tasks/file-vat-omavero.md`,
`tasks/file-vat-direct.md`), the `vero-fi` skill and `--help` tell the agent to
read `outcome` (`recorded`, `settled`, `already_recorded`) and to give each
replacement its own evidence reference, because repeating one with an earlier
replacement's reference records nothing.

No figure, authority request or condition for sending changed.

## Verification

- New process test covers repeating a recorded replacement with a different
  remote-status evidence reference both when the recorded filing had no such
  reference and when it had a different one; it asserts `already_recorded`, the
  `notice`, the kept reference and unchanged filing count.
- CLI test asserts the JSON `notice` and the human line both say the new
  reference was not stored.
- `scripts/ci-local.sh` passed (fmt, clippy, cargo-deny, stable and MSRV builds
  and tests, user-guide check and practice month).

## Decisions for later review

- Report the dropped reference through an optional string `notice` on the
  successful `already_recorded` response, appended to the text line, instead of
  making the repeat an error or adding an error code. Alternative: refuse the
  repeat or print the reference only in JSON. Kept as a notice because repeats
  are idempotent and may follow a lost response; making them fail would turn a
  harmless replay into an error, and the text line must say it as clearly as
  the JSON field.
- Keep the recorded filing untouched and report that the new reference was not
  stored, rather than rewriting evidence on an immutable filing. Alternative:
  update the filing's remote-status reference. Rejected because recorded
  filings are immutable and the outbox/settlement evidence has its own path for
  legacy uncertain attempts.
