# Focused review: company-home backup coverage

Snapshot: `2a7087d..b0cfa93`. Reviewed the Finnish and English guide and
restore regression for a duplicate authority filing after restore. The
independent check targeted the irreversible boundary: a user or agent must
not approve a later filing that is missing from the restored records.

| Role | Model | Call ID |
|---|---|---|
| Finder | `gpt-6-astra` | `b3fd598b15704c4ba0223cab623fd08e` |
| Context continuation (exact diff) | `gpt-6-astra` | `1d094e437cfc47f49ec83b767148b6fb` |
| Independent verifier | `claude-fable-5-2` | `45724bc840ea4dfbb56852e91bc0c765` |

All three calls were recorded and verified under receipt
`2026-12-22-llm-review-home-backup-coverage`.

The finder returned no concrete defect. The verifier identified three gaps
in the instructions and one limitation to state more explicitly. Findings
below refer to the English page in the snapshot; the paired Finnish page had
the same gaps. The assessment records the disposition after local checks.

## F1 — Should fix: a stale approval looks like work to continue

`docs/user/en/tasks/back-up-and-restore.md:71`. A backup taken after opening
`ApproveFiling` but before the send can show the original approval request
even though the original home since sent the filing. The snapshot warned
against starting the same report but did not call out approving the old gate.
The focused CLI test now shows the restored run still awaits approval while
`file-vat status` reports `not_filed` without asking the authority. The VAT
period preflight runs at start, not at approval. Both guides now require
checking later sends before approving, resuming or starting any filing.

## F2 — Should fix: the restore checklist does not surface old gates

`docs/user/en/tasks/back-up-and-restore.md:87`. Voucher verification and period
state do not identify an open approval gate. Verified that `run list --open`
is read-only and includes awaiting and interrupted runs. Both guides now ask
the agent to list open runs, and the example includes that command and a VAT
status check. These are local clues, not a substitute for checking newer
records and the authority.

## F3 — Should fix: the Incomes Register link opens the sending instructions

`docs/user/en/tasks/back-up-and-restore.md:74`. The target begins with making
a new report; reconciliation is below in a collapsed block. The link now
leads to the troubleshooting section for an uncertain filing outcome, which
instructs the agent to query the authority without submitting. This is a
navigation fix, not a missing code fence for a recorded send.

## F4 — Should fix: an older copy cannot rebuild missing delivery records

`docs/user/en/tasks/back-up-and-restore.md:81` and `:104`. The requirement to
bring the records up to date was sound, but the guide did not say that the
backup itself cannot reconstruct an absent attempt. A newer intact copy is
the direct recovery path. If none exists, the guide now says to leave filing
paused for the affected reports until status and records have been resolved.
It does not tell users to record a lost API filing as if it were filed by
hand. Automatic reconstruction is the known limitation, not part of this
issue's implementation.

## Coverage and remaining limit

For a complete copy, the test independently checks the copied outbox row
and the journal-backed fence, then reconciles through a read of the scripted
authority. The outbox alone is not the VAT period fence; the guide requires
both stores. A stale copy that lacks the dispatch cannot be made sufficient
by a clean integrity check or a local filing status. No live authority calls
or partial-copy recovery were tested. No confirmed review finding remains
unaddressed in the guide; the stale-copy limitation remains by design of
this slice. No follow-up issue was filed.
