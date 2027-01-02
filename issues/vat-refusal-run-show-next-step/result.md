# run show after a pre-send VAT refusal

A pre-send authority refusal is now journalled beside the approval as the new
`filing_refused_before_send` event, carrying the refused effect and the outer
error code. The fold keeps the latest refusal until the filing effect starts
executing, so `run show` and `run list` give one `next_command` instead of the
old `<approve|reject>` placeholder:

- after a failed status read (`VAT_STATUS_UNKNOWN`), the message says the
  attempt sent nothing, gives the single approve command to retry when the read
  is available, and retains the restored-home warning to check OmaVero and
  allow for processing delay before approving in a copy whose original home
  may have filed;
- after a definitive refusal (`VAT_FILING_NOT_FILEABLE`), the message says to
  reject the run, gives the single reject command, and points to OmaVero and a
  new preview only if a filing is still needed.

No figure, authority request or condition for sending changed. An uncertain
send is never routed through this retry guidance; its effect is not a planned
approved filing and keeps the existing reconcile guidance.

## Journal compatibility

A journal written by an earlier version remains readable: existing event
encodings are unchanged, and a run with no refusal event falls back to the
previous generic message instead of guessing retry or reject.

An older version reading a journal that contains the new
`filing_refused_before_send` event cannot deserialise its `EventPayload` and
fails the journal read as `JOURNAL_CORRUPT`. `run show` errors and `run list`
lists that run as an unreadable open entry; it does not skip the event and
therefore cannot report the filing as sent. No schema version bump or store
migration was needed.

## Verification

- Focused process and CLI VAT tests passed, including `run show` in a new
  process after both a failed read and a definitive refusal, retrying the same
  run after a failed read, approving the same replacement run again after a
  drift refusal once the status matches, and rejecting a drift-refused run,
  starting a new `file-vat replace`, and approving it.
- The review of the combined diff (`review.md`, `assessment.md`) found one
  confirmed issue: retry guidance dropped the restored-home warning. Fixed in
  `3452ca8d`, with wording refined in `764271db`, and a CLI test asserting the warning remains.
- `scripts/ci-local.sh` passed (fmt, clippy, cargo-deny, stable and MSRV builds
  and tests, user-guide check and practice month).

## Decisions for later review

- Add a dedicated journal event, `filing_refused_before_send`, rather than
  recording `EffectRejected` on `submit-filing`. Alternative: reuse
  `EffectRejected`. Rejected would make the effect terminal and indistinguishable
  from a failed attempt, breaking retry of the same approval and blurring a
  pre-send refusal with an uncertain send.
- Record the outer `ProcessError` code (`VAT_STATUS_UNKNOWN` or
  `VAT_FILING_NOT_FILEABLE`), because that is exactly the retry-versus-reject
  distinction `run show` needs; the specific authority detail remains on the
  refused command's error. Alternative: journal the inner preflight code too.
  Left out to keep the event minimal; adding it later would be additive.
- Keep the old generic next message as the fallback for journals without a
  refusal event. Alternative: infer from the latest error elsewhere. Older
  journals have no recorded refusal, so the conservative generic message is the
  honest fallback.
