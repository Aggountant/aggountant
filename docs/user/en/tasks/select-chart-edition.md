# Switch the chart edition for a fiscal year

When a new chart edition adds accounts and keeps every old account unchanged,
you can select it for an open fiscal year. Activation posts no voucher and
changes no sealed voucher: new postings and the financial statements use the
new version from the fiscal year you choose onward.

## Before you start

- The company home has been upgraded with `aggountant home upgrade --apply`,
  so the new edition's chart snapshot and role metadata are present.
- No period close, year-end run or unfinished filing is in progress. The
  chosen fiscal year and every later fiscal year are not sealed.

## How to do it

1. **Ask the agent to show the chart editions and the selection.**

   > Show which chart editions are installed and which one I can select for
   > fiscal year 2026.

2. **The agent shows the selection and eligibility.** `chart editions` reports
   the installed and available versions, the selected version, selection
   boundaries, the fiscal year's dates and whether each version can be
   activated or rolled back. If blockers exist, the agent names the run or
   sealed fiscal year causing them.

3. **The agent prepares a preview.** `chart activate --dry-run` or
   `chart rollback --dry-run` performs every check without writing anything.
   It shows the selection before and after, the fiscal year's dates, the
   account difference, proof that the new edition contains the old one with the
   same meaning, affected voucher and period states, and the operation hash
   (`plan_hash`).

4. **Check and approve.** Confirm that the fiscal year and version are right
   and that the account difference is exactly the addition you approved. Tell
   the agent that you approve the preview. Only then does the agent run the
   same command with `--apply --expect <plan_hash>`.

5. **The agent writes the selection.** If the books or run state changed after
   the preview, apply refuses and the agent makes a new preview. The selection
   is written as one file; an interrupted attempt leaves either the old or the
   new selection, and retrying continues from there.

<details>
<summary>Commands the agent runs</summary>

```sh
aggountant home upgrade --dry-run
aggountant home upgrade --apply
aggountant chart editions --year 2026
aggountant chart activate --from-year 2026 \
  --version fi-general-2026@<64-character digest> --dry-run
aggountant chart activate --from-year 2026 \
  --version fi-general-2026@<64-character digest> --apply --expect <plan_hash>
```

`chart editions --year` shows the version's full identifier; copy it as it is
into the command. `home upgrade --dry-run` reports whether the home still lacks
the new edition's snapshot or role file. `chart activate --dry-run` writes
nothing. `chart rollback --dry-run` and its `--apply --expect` work the same
way when you want to remove the last selection boundary before the new edition
has been used.
</details>

## Done when

- `chart editions --year 2026` shows the selected version you activated and a
  boundary at the right fiscal year.
- `voucher verify` replies `chain ok`.
- New vouchers and the financial statements use the new version; vouchers
  sealed before the selection keep their original version.

## Limitations

- Only a reviewed, strictly additive edition can be selected: it keeps every
  old account the same and has the same family and an approved role sidecar.
  Removing, renaming or re-kinding accounts needs its own review and
  reconciliation. See
  [What is ready and what is not](../reference/status.md#company-home-and-setup).
- Rollback is available only for the last selection boundary and only before
  its first durable use: even one voucher pinned to the new edition, a changed
  period state or a sealed fiscal year prevents it. Rollback removes only the
  selection, not the installed snapshots or role files.
- A selection does not change a sealed voucher or allow posting in a closed
  period. Adopting a new account does not move earlier figures to it.

## See also

- [Upgrade aggountant](upgrade.md)
- [Prepare the financial statements](year-end.md)
- [The company home: what is stored where](../concepts/company-home.md)
