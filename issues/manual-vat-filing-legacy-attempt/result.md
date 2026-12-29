# Legacy manual VAT filing settlement

A pending outbox attempt in a slot that already has a manual filing can now be settled without recording another filing. Repeating `file-vat complete-manual` with the recorded channel and evidence reference plus `--remote-status-evidence-ref` settles the pending attempt, stores the supplied reference with the outbox resolution, and leaves the recorded filing untouched. The same works for a manual replacement in a later slot, with `--replacement`.

While a pending attempt belongs to a slot with a filing, the recovery message contains the exact command with the recorded channel and evidence references (and the recorded remote-status reference when one exists). `file-vat complete-manual --replacement` is refused before recording anything and points to that command. A genuine replacement works after settlement. An older manual replacement repeated after a lost settlement answer is replayed without appending another filing.

The user guide in Finnish and English now covers the upgrade status of a period adopted through `file-vat reconcile`, the legacy hand-filed case, and the exact settling command. `--help`, the bundled `vero-fi` incident notes and `CHANGELOG.md` describe the same behaviour. No new error code was added; the refusal keeps the existing `OUTCOME_UNKNOWN` text inside `INVALID_ANSWER`.

## Verification

Process-level tests cover the pre-fence history with `outbox_resolutions` dropped for:

- a closed not-filed Run with a manual first filing settled without another filing, durable evidence storage, unchanged filing history, refusal of `--replacement`, and a working replacement afterwards;
- a later-slot manual replacement, including repeated settlement after a later replacement is in force;
- an adopted reconciled filing settled by running `reconcile` once more;
- stale absence evidence: a retry after confirmed absence times out again and one fresh "not found" answer does not release a third send.

`scripts/ci-local.sh` passed after the final fixes (stable and MSRV 1.89 builds and tests, fmt, clippy, cargo-deny, bilingual guide check and practice month). All requests in tests used scripted transports or loopback mocks; no authority service or real company home was contacted.

Trying the built program by hand in a practice home, following only its own
messages, found two more defects, both fixed with a test. The printed command run
as it stands was accepted: `<evidence-of-authority-status>` became the evidence and
settled the uncertain send. And settling answered "VAT filing recorded" although
nothing new was recorded; `outcome` now tells `recorded`, `settled` and
`already_recorded` apart.

## Decisions for later review

- Store the later remote-status evidence reference on the outbox resolution (`RecordedFilingWithEvidence`, with an additive nullable `evidence_ref` column on `outbox_resolutions`). Alternative: add a ledger evidence table or rewrite the filing's remote-status field. Rejected because the recorded filing is immutable and the evidence is what settles the outbox attempt; existing outboxes without the column read it as absent.
- Settle by repeating `file-vat complete-manual` with the recorded channel and evidence plus the remote-status flag. Alternative: a dedicated settlement command. Rejected because the existing completion path and its repair case already own the manual-filing slot and issue specified this natural form.
- An exact repeat of an already recorded manual filing with remote evidence or `--replacement` replays without a write; a plain second first completion without remote evidence keeps its existing `PERIOD_TRANSITION_CONFLICT`. Alternative: make every repeat idempotent. Rejected because the CLI's documented refusal for a second plain completion is existing behaviour and the data-loss risk is the replacement history.
- Quote evidence references in recovery commands only when they contain shell-special characters. Alternative: always single-quote. Rejected because ordinary references remain the readable exact command while special permitted characters stay safe to copy.

## Known limit

A blocked payroll resend parks with `OUTBOX_DISPATCH_BLOCKED` and has no reconcile command. It is unreachable while `run-payroll` refuses earlier; this change does not alter that path.
