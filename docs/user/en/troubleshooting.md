# When something goes wrong

Find what you noticed below. If there is an error code on screen, see also
[Error codes](reference/error-codes.md).

Most errors are deliberate stops: aggountant refuses to do something that
would make the books wrong. A refusal leaves the books as they were.

## You don't know what's wrong

Ask the agent to run `aggountant doctor`. It shows which company home was
selected and why. It checks the databases and their versions, the voucher
chain, the chart and its VAT roles, and the skills at the default installation
location. If it finds no aggountant skills there, it warns rather than passing
that check. For a custom `skill install --target` directory, use
`aggountant doctor --skill-target <DIR>`; other locations are not searched.
It flags open runs and uncertain filings in the run journals. If
you use direct filing, it also checks the local settings and certificates.
Filing by hand or in an authority's web service does not require setting up
direct filing to pass this check.

Run the check while no other command is using the home. An empty SQLite WAL
or a leftover `-shm` file is not a problem. With a non-empty WAL or a rollback
journal, `doctor` checks the database using a private temporary copy outside
the home. If it cannot safely check a database, the check fails. If the home
was in use, wait for the other command to finish and run `doctor` again.
Don't delete the original journal files. `doctor` does not change the home or skill installation,
upgrade databases or contact authorities.

The report puts problems first and tells you what to do next. For agents,
`aggountant doctor --json` returns each check and a summary: the exit code is
1 if any check failed, otherwise 0. Both formats count all four statuses:
`ok` (passed), `warn` (needs attention), `fail` (the check found a problem or
could not verify the data), and `skipped` (a prerequisite prevented the check
from running). If a run journal shows an uncertain VAT filing and the books
cannot be consulted, the warning still says not to resend.

`doctor` also checks that every attachment file a sealed voucher refers to is
still present. Vouchers without an attachment, older recognised voucher forms
and references kept outside the home do not count as missing; a reference the
program cannot judge is named by voucher number instead. The check tests file
presence only, not the file's content against its recorded hash. When files are
missing it reports how many attachment files and vouchers are affected, and
`aggountant doctor --json` lists the affected voucher numbers under
`artifact_references.affected_vouchers`. Restore the missing files from
another complete copy of the home or from the original home; `doctor` does not
repair anything.

| Check IDs | What they check |
|---|---|
| `home.resolution`, `home.initialized` | Which home was selected and whether it is initialized |
| `skill.sync` | Whether the installed skills match this binary |
| `store.fiscal`, `store.pii`, `store.outbox` | Fiscal, personal-data and delivery databases |
| `store.artifacts` | Whether the attachment directory can be opened |
| `ledger.voucher_chain`, `ledger.chart_vat_roles` | Voucher chain, active chart of accounts and VAT roles |
| `ledger.artifact_references` | Whether attachment files referenced by sealed vouchers are present |
| `process.open_runs`, `process.unknown_filings` | Unfinished runs, unreadable journals and uncertain filing outcomes |
| `authority.vero_fi`, `authority.tulorekisteri` | Local readiness for direct filing to Vero and the Incomes Register |

## A run was interrupted

**What probably happened.** The computer crashed, the connection dropped or
the agent's session ended in the middle of a month's close, a filing or the
year-end run. A run saves every step, so nothing was lost.

**Check.** Ask the agent to show the runs and their state: "show the runs in
progress".

**Do this.** Ask the agent to continue the run. The run first checks the
actual state of the books. If, for example, the month had already closed
before the crash, the run notices that and does nothing a second time.

| Run | Continuing |
|---|---|
| month's close (`cp-…`) | `aggountant run resume --run-id cp-…` |
| VAT return (`fv-…`), stopped before sending (`running`, `reconcile` `executing`) | `aggountant run resume --run-id fv-…` |
| VAT return (`fv-…`), uncertain submission | `aggountant file-vat reconcile --run-id fv-…` |
| VAT return (`fv-…`), interrupted while sending | `aggountant file-vat status --period YYYY-MM`, then the command it names ([below](#a-vat-filing-was-interrupted-while-sending)) |
| Tulorekisteri report (`wr-…`), uncertain submission | `aggountant file-wage reconcile wr-…` |
| a correction of a Tulorekisteri report (`wc-…`), uncertain submission | `aggountant file-wage correction status wr-…` |
| employer's separate report (`er-…`), uncertain submission | `aggountant file-wage employer-report status --month YYYY-MM` |
| year-end (`cy-…`) | `aggountant close-year resume --run-id cy-…` |

A VAT return run that stopped before anything was sent ends as `not_filed`
when resumed, with the code `VAT_INTERRUPTED_BEFORE_FILING` on its
`reconcile` step. A run in the state `not_filed` is finished: the return was
not filed by it and nothing was sent, so it needs nothing and does not stop a
new run for the period. If the run may already have begun sending, resuming
refuses (`VAT_FILING_UNRESOLVED`) and names `file-vat status`.

**Do not** start a filing again from the beginning. The program does not
send a filing to an authority again on its own, and you should not send one
by hand either until you know whether the first one got through.

## A run directory has no journal

**What probably happened.** A directory under `process/runs` holds run state but
no journal `events` directory. A crash between saving a run's state and its
first journal event can leave one, or a stray file can end up in an empty
directory. aggountant refuses with `JOURNAL_CORRUPT` and stops VAT commands
until it is moved away, because the directory may belong to a filing whose
outcome is unknown.

**Do this.** Keep the directory as evidence. Restore the journal from a
verified backup if you can. If the directory may hold the state of a filing,
find out whether the filing was accepted (for VAT, check OmaVero) and resolve
its outcome first. Only when no filing is in doubt move the directory out of
`process/runs`, for example to a backup outside the company home, and run the
command again. A directory whose only entries are `lease` and dotfiles such as
`.DS_Store` is treated as an empty leftover and ignored.

**Do not** delete the directory instead of keeping it, and do not move it out
and file again while a filing it held may have been accepted.

## A month is stuck in closing

**What probably happened.** The month's close is still waiting for your
answer. The other possibility is that the close was rejected with an earlier
version, or the computer crashed during the rejection. The program refuses to
record in the month with `PERIOD_CLOSING` and to start a new close with
`PERIOD_TRANSITION_CONFLICT`.

**Check.** Ask the agent to show the month's state and the state of the close
run.

**Do this.** If the close run's state is `awaiting_gate`,
[approve or reject the close](tasks/close-month.md). If it is `rejected`, ask
the agent to continue the run (`aggountant run resume --run-id cp-…`). The run
then finishes the rejection and returns the month to `open`, and you can again
record in the month and start a new close.

**Do not** try to change the state by hand in the files.

## Vouchers seem to have disappeared

**What probably happened.** The command hit the wrong home. A mistyped
`--home` path or a command run from the wrong directory can point to another
home, or to a directory that holds no books. The real books are safe where
they have been all along. Where no home has been set up, the command stops
with the code `HOME_NOT_INITIALIZED` and writes nothing. The error message
names the path the command looked at and how that path was chosen.

**Check.** Ask the agent to run `aggountant config show`. It tells you which
home is in use and where that came from: the option, the environment
variable, the configuration file, a directory marker, or the default, which is
the `accounting` subdirectory.

**Do this.** Fix the path or
[set the right home as the default](concepts/company-home.md#how-aggountant-finds-the-home).
Earlier versions could leave an empty home behind in the wrong place (an
`accounting` directory with `fiscal.sqlite` and `artifacts/`). You can delete
it once you have checked that it holds no vouchers.

**Do not** run `init` again to "fix" the home. It does not touch an existing
home, but in the wrong place it sets up new, empty books.

## The bank balance does not match the statement

**What probably happened.** A transaction on the statement is missing from the
books, or the same transaction has been recorded twice. The usual double
booking is a purchase whose receipt was recorded against the bank account even
though its payment is also recorded from the statement. A receipt's
counter-account is trade payables 2700 (or 2740), and the statement row clears
the payable
([When the purchase is also on the bank statement](tasks/record-receipts.md#when-the-purchase-is-also-on-the-bank-statement)).

If the bank balance matches but trade payables hold an amount no supplier is
owed, the same purchase was probably recorded as a payable from the receipt
and again as an expense from the statement row.

**Check.** Ask the agent to compare the month's bank account postings with the
statement rows and find the transactions that are missing or appear twice.
The difference is often exactly the amount of one receipt.

**Do this.** Ask the agent to record the missing transaction and to cancel
the one recorded twice with a
[reversing entry](tasks/correct-voucher.md). Do this before the month's
close, so the correction lands in the same month.

## The return does not show in OmaVero

**What probably happened.** The Tax Administration has received the return
but has not processed it yet. A return sent through the API has usually shown
in OmaVero only about half a day later
([Received is not processed](concepts/filings.md#received-is-not-processed)).

**Check.** Ask the agent to query the return's status
(`aggountant file-vat status --period 2026-03`). The command sends nothing and
changes neither the books nor the run. When the period has an
acknowledgement, the command asks the Tax Administration how the return shows
there and reports one status:

- `received`: there is an acknowledgement, but the Tax Administration does
  not show the return yet.
- `pending_authority_processing`: the Tax Administration is processing the
  return or still shows an earlier one.
- `processed`: the Tax Administration has processed the return with the
  figures you approved.
- `processed_values_differ`: after the acknowledgement the Tax Administration
  has processed a return whose figures differ from the ones you approved. The
  answer lists each differing field with both amounts (`differences`, also in
  the message). Compare those fields in OmaVero. A field the Tax
  Administration leaves out is not a difference when the figure you approved
  is zero.

The acknowledgement proves the return was filed, even if it does not show in
OmaVero yet. If the status query fails (`VAT_STATUS_UNKNOWN`), the status
could not be found out, but the return has still been filed. If the outcome
of the submission is uncertain, the command points to `file-vat reconcile`
([The outcome of a filing is uncertain](#the-outcome-of-a-filing-is-uncertain)).
If the run was interrupted while sending, the command asks the Tax
Administration about that run's return
([A VAT filing was interrupted while sending](#a-vat-filing-was-interrupted-while-sending)).

**Do this.** Wait until the next working day. If the return still does not
show, or the due date is close, call the Tax Administration's VAT service.
For the call the agent gathers the period, the acknowledgement's identifier
and timestamp, the Business ID and the fields that were sent.

**Do not** send the return again because it does not show yet. A second
submission would be a replacement return at the Tax Administration, and
aggountant refuses a new filing run for a period that has already been filed
(`PERIOD_TRANSITION_CONFLICT`).

## The outcome of a filing is uncertain

**What probably happened.** The connection dropped or the authority's service
returned an error during sending, or the service reported success without a
readable receipt. The program does not know whether the filing got through,
and the run stays in
[a state that needs attention](concepts/filings.md#uncertain-outcome).

**Check.** Ask the agent to query the status from the authority. The query
does not send the filing.

**Do this.**

- If the authority has exactly the same filing, the run ends without a new
  submission.
- If the filing does not show or differs, wait and ask the agent to query
  again later, or check OmaVero or Tulorekisteri's e-service yourself.
- For a VAT return, the run closes as not filed once the Tax Administration
  has answered "not found" twice, at least one bank day apart. The command's
  response says from which moment the second query counts
  (`next_check_from`): the same time of day on the next bank day. After the
  run has closed, start a new filing run for the period.
- If you decide to file by hand, first make sure the API submission did not
  get through. Recording a VAT return filed by hand then requires evidence of
  the Tax Administration's status.

**Do not** repeat the approval or start the filing again before that.
Repeating the approval does not send again, and aggountant refuses a new VAT
filing run for the same period (`VAT_FILING_UNRESOLVED`), because it could
produce a duplicate return.

If a restored home has the outbox but not the original run,
`file-vat status --period …` reports `outcome_unknown`. The outbox blocks
another send, but `file-vat reconcile` needs the original run. Restore it if
available. Otherwise, check the outcome in OmaVero or with the Tax
Administration. Once the correct return is on file, record it with
`file-vat complete-manual` (add `--replacement` for a replacement) and supply
remote status evidence. If the earlier return did not get through, settle the
filing with the Tax Administration before recording it.

After an upgrade, a period whose return was adopted through
`file-vat reconcile` can show `outcome_unknown` until the
`file-vat reconcile --run-id …` command it names is run once more. The filing
is already recorded; the extra run only settles the outbox record and sends
nothing.

Status may also ask you to reconcile an older run already closed as not filed.
Follow the command it names: the old checks were not tied to an outbox
attempt, so the two checks must be made again before a new send.

A return filed by hand after a run closed as not filed, and recorded without
remote status evidence before the upgrade, can also show `outcome_unknown`
with no run left to reconcile. Repeat `file-vat complete-manual` with the
channel and evidence reference the books show and add
`--remote-status-evidence-ref` with evidence of what the Tax Administration
holds. `file-vat status` prints the exact command. It settles the outbox
attempt without recording another filing or rewriting the recorded one; the
recorded filing alone does not prove that the earlier send did not arrive.
While the attempt is unsettled, `file-vat complete-manual --replacement` is
refused before recording anything, because it would add a filing that was
never made. A genuine replacement works once the attempt is settled.

## A VAT filing was interrupted while sending

**What probably happened.** The computer crashed or the session ended while
the VAT return was being sent, and the outcome was not saved. The return may
or may not have got through. The run shows the filing as still in progress,
and aggountant refuses a new filing run for the period
(`VAT_FILING_UNRESOLVED`).

**Check.** Ask the agent to query the status
(`aggountant file-vat status --period 2026-03`). The command looks at what
the interrupted run left behind and asks the Tax Administration. It sends
nothing and records nothing. It reports one status:

- `interrupted_filed`: the Tax Administration accepted the return. Either the
  acknowledgement was saved before the interruption, or the Tax
  Administration shows the return you approved as processed.
- `interrupted_not_filed`: the return did not reach the Tax Administration,
  or the Tax Administration refused it outright, and the Tax Administration
  has no return for the period.
- `filing_interrupted`: not settled yet. The return may have reached the Tax
  Administration, which does not show it yet, or the Tax Administration shows
  something else for the period.

**Do this.** Ask the agent to run the command the status names
(`aggountant file-vat reconcile --run-id fv-…`). It records the answer:

- If the Tax Administration accepted the return, the command records the
  filing and its acknowledgement, when there is one, and the run continues to
  the payment step. Nothing is sent.
- If the return did not reach the Tax Administration, the command closes the
  run as not filed and stores the Tax Administration's answer in the run.
  Start a new filing run for the period. It sends the return once.
- If the return may have reached the Tax Administration but does not show,
  proceed as with an
  [uncertain outcome](#the-outcome-of-a-filing-is-uncertain). A return can
  take days to show, so the run closes only after the second "not found"
  answer.

If the run sent nothing but the Tax Administration shows the return you
approved as processed, the return was filed some other way. Confirm it in
OmaVero and ask the agent to record it as filed by hand
(`file-vat complete-manual`, with the Tax Administration's answer as
evidence). After that, `file-vat reconcile` closes the interrupted run without
claiming that filing.

If the query fails (`VAT_STATUS_UNKNOWN`), nothing changes. Ask again later.

**Do not** start a new filing run or file by hand before the status has said
what happened. An unknown answer is not a reason to file again.
`file-vat retry` applies only to the payment step, not to the return. It does
not resend an uncertain payment: check with the bank first.

## The report is already in Tulorekisteri

**After restoring a backup**, check the Tulorekisteri e-service for earnings
payment reports and employer's separate reports before approving any sends.
The restored company home may be missing later submissions and receipts.

**If you see `RDV0031` or a message that the report is on file,** a report with
that payer's report reference has already been submitted. The code does not
say whether the report on file matches the approved preview. For an earnings
payment report, a reused delivery reference (`DDVS0280`) or a different or
unusable delivery creation timestamp also calls for a comparison in the
e-service. Do not send it again, file a new original in the e-service,
or change `source_reference`.

Open the report in the e-service and compare it with the preview. If the
report in force matches, give the agent the e-service references to record
with `complete-manual`: for an earnings payment report, the delivery and
report references; for an employer's separate report, the month, the report
reference and the version if known. If you cannot find the report or verify
its contents, leave the run unsettled. If the report needs to change,
identify the report first and use the replacement or cancellation procedure
rather than filing a new original.

## Tulorekisteri rejected the report

**What probably happened.** Tulorekisteri has processed the report and
rejected it. The run stays in a state that needs attention. The program does
not show Tulorekisteri's error text, because it may contain a personal
identity code.

**Check.** See the exact error in Tulorekisteri's e-service. Before sending
anything, check that the report is not already there. If the reference is
already in use, follow [The report is already in Tulorekisteri](#the-report-is-already-in-tulorekisteri).

**Do this.** Once you know the rejection is not for a report that is already
on file, what you do depends on which report was rejected:

- A travel allowance report: file it in Tulorekisteri's e-service and give
  the agent the delivery and report identifiers the service gave you, as it
  shows them (with hyphens). The
  agent records them in aggountant
  (`aggountant file-wage complete-manual wr-… --ir-delivery-id … --ir-report-id …`).
  The same fallback works when the API submission fails for some other
  reason. The command records only a report that, as far as aggountant knows,
  Tulorekisteri has not yet accepted. For an accepted report it refuses
  (`WAGE_REPORT_ALREADY_ACCEPTED`), and
  [the correction is made with the program](tasks/report-travel-allowances.md#correct-an-accepted-report).
- A correction: the original report is still in the register as it was. Fix
  the cause of the rejection and ask the agent to preview the correction
  again.
- An employer's separate report: fix the cause of the rejection and ask the
  agent to preview and send the report again. You can also file the report in
  the e-service, and the agent then records its reference
  (`aggountant file-wage employer-report complete-manual --month … --ir-report-id …`).

**Do not** make a new original report in the e-service before you have
checked whether an uncertain API submission already got through. Do not
change the payment identifier or the payment date to get round the rejection
either, because that would quietly create a new report.

## The VAT return run waits for payment

**What probably happened.** The return was sent with an earlier version of
aggountant, which left a return with tax to pay waiting at the payment
approval `ApprovePayment`. aggountant has no payment connection, so that
approval cannot go through. The month has been filed (`vat_filed true`).

**Do this.** Pay the tax yourself with the OmaVero reference. The agent ends
the run with `file-vat user-pays --run-id fv-…`; it sends nothing and records
that you pay the tax, not that it has been paid.

## The chain check fails

**What probably happened.** The voucher database has been handled with
something other than aggountant, or the file is damaged.
`aggountant voucher verify` checks that no sealed voucher has been changed or
deleted.

**Do this.**
[Restore the home from a backup](tasks/back-up-and-restore.md) and run the
check again.

**Do not** try to fix the database by hand. That does not make the chain
whole again, and you may lose the record of what happened.

## A run does not continue after an upgrade

**What probably happened.** The run was started with an older version of the
program, and the run's definition has changed since
(`WORKFLOW_VERSION_MISMATCH`).

**Do this.** Give the agent permission to
[move the run to the new version](tasks/upgrade.md).

## aggountant does not open the home's database

**What probably happened.** The command stopped with the code `STORE_ERROR`,
and the message says the voucher database (`fiscal`) or the personal data
database (`pii`) was written by a newer aggountant
(`written by a newer aggountant`). The newer version changed the database's
format when it opened it, and the older version can no longer read it. This
happens when the program was switched back to an older version after an
upgrade, or when the home is used on a machine with an older version. The
command changed nothing, and the books are safe.

**Check.** Ask the agent to show `aggountant --version` and the whole error
message.

**Do this.** Install the aggountant version that wrote the home, or a newer
one ([Upgrade aggountant](tasks/upgrade.md)), and run the command again.

If the message says the database predates format upgrades
(`predates the schema-migration framework`), the home was set up with a very
early development version. Open it with the version that set it up. Delete
the home and set it up again with `init` only after you have checked that it
holds no real books, for example when it is the home of the
[practice month](start/practice-month.md). If it holds a real company's
books, leave it as it is and report the situation in the project's
[issue tracker](https://github.com/aggountant/aggountant/issues).

**Do not** edit, delete or set up the home again to make the command work.
The database holds the sealed vouchers, the filed returns and personal data,
and the only place to get them back from is a backup.

## A return was marked filed although nothing was sent

**What probably happened.** The environment variable `AGGOUNTANT_BROKER_SCRIPT`
is set. It is meant only for testing the program and replaces the Tax
Administration's responses with pre-written ones. `file-vat` can then mark a
period as filed even though nothing was sent.

**Check.** Ask the agent to check whether the variable is set. The command
also says so itself: its output has the field `test_seam` (an error too), and
without the `--json` option a warning starting
`warning: AGGOUNTANT_BROKER_SCRIPT is set` goes to standard error.

**Do this.** Unset the variable and
[file the return in OmaVero](tasks/file-vat-omavero.md). Marking the period as
filed is permanent, so report the situation in the project's
[issue tracker](https://github.com/aggountant/aggountant/issues).

**Do not** file real returns while the variable is set.

## See also

- [Error codes](reference/error-codes.md)
- [What is ready and what is not](reference/status.md)
- [Filings and uncertain outcomes](concepts/filings.md)
