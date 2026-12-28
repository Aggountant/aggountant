# Plan — readable trial voucher output

The figures were right; the words were not. A person reading the trial
commands should see voucher numbers, plain state words and what changed in the
content. Versions, IDs and hashes stay in `--json`, where a tool or a bound
approval needs them. Times are shown in Finnish local time to the second.

## Output wanted: the same case before and after

The case is Esimerkki Oy's trial month: receipt #1 booked to the wrong account
7700 and edited to 7690, receipt #2 first booked without VAT and then edited to
domestic input VAT 25.5%, duplicate invoice #3 voided, payroll #4 split and
merged, and the changes undone.

### Showing a voucher

Before:

```
voucher #1 live v1 (2026-03-11) Pilvipalvelu Oy, palvelinvuokra maaliskuu 2026
    7690 Atk-laite- ja ohjelmistokulut      debit   98.80 EUR
    1763 Arvonlisäverosaaminen              debit   25.20 EUR
    2700 Ostovelat                          credit 124.00 EUR
document live entries: #1 live v1
```

After:

```
voucher #1 — live
2026-03-11  Pilvipalvelu Oy, palvelinvuokra maaliskuu 2026
    7690 Atk-laite- ja ohjelmistokulut      debit   98.80 EUR
    1763 Arvonlisäverosaaminen              debit   25.20 EUR
    2700 Ostovelat                          credit 124.00 EUR
VAT: domestic-input 25.5% (net 7690, contra 2700, source 124.00 EUR)
document live entries: #1
```

A retired voucher says `voucher #3 — retired` and its last retirement line,
and a reversal is named by the number it reverses (`reversal of #1`), never by
its ID or version.

### History and changes

Before:

```
voucher #2 history
changeset 7  2026-12-28T17:08:25.266541122+00:00  cli agent  "wrong VAT treatment"
  voucher.retire #2 live v1 -> #2 retired v2
  voucher.create #2 live v1
changes: 2
changeset 7  2026-12-28T17:08:25.266541122+00:00  cli agent  "wrong VAT treatment"  voucher_change  #2 retired v2
```

After:

```
voucher #2 history
changeset 7  2026-12-28 19:08:25  agent  "wrong VAT treatment"
  edited #2
    - 7700 Toimistokulut                      debit   31.00 EUR
    + 7700 Toimistokulut                      debit   24.70 EUR
    + 1763 Arvonlisäverosaaminen              debit    6.30 EUR
      2740 Muut lyhytaikaiset velat           credit  31.00 EUR
    VAT: no VAT -> domestic-input 25.5% (net 7700, contra 2740, source 31.00 EUR)
```

`voucher changes` lists each changeset in words with its local time, reason
and the same compact content change (`edited #2`, `voided #3`, `split #4 into
#4 and #7`, `merged #4 and #7 into #4`), and `voucher changes <seq>` shows the
same detail with numbered operations, no IDs or raw kinds. Date, amount,
account and VAT changes each appear as their own old `-` and new `+` lines.

### Number register

Before:

```
number  state    voucher
3       retired  (no current live entry)
        voucher.retire: duplicate invoice
        voucher.retire: duplicate invoice
7       retired  (no current live entry)
        voucher.retire: merge payroll back (replaced by #4)
        voucher.retire: undo payroll split (replaced by #4)
```

After:

```
number  state    voucher
3       retired  (no current live entry)
        reason: duplicate invoice
7       retired  (no current live entry)
        reason: undo payroll split (replaced by #4)
```

Each retired number gives the reason for its present retirement only. A number
that returned through an undo shows its present state and, if live again, its
live voucher; an earlier retirement that was undone is no longer its state.

### Verifying the chain

Before:

```
chain ok — 3 vouchers, head #2
```

After, on a trial home:

```
chain ok — 1 live voucher, 3 entries in the chain, head changeset 2
```

On an ordinary home the same two counts are printed (they are equal there).

### Change preview and apply

Before:

```
dry run: edit voucher #1 live v1 — nothing written
before:
  #1 live v1 (2026-03-11) ...
after:
  #1 live v1 (2026-03-11) ...
...
applied edit in changeset 2: retired #1 retired v2, created #1 live v1 (replayed=false)
```

After:

```
dry run: edit voucher #1 — nothing written
before:
  #1 live (2026-03-11) ...
after:
  #1 live (2026-03-11) ...
...
applied edit in changeset 2: edited #1 (replayed=false)
```

A void says `voided #3`; a split says `split #4 into #4 and #7`; a merge says
`merged #4 and #7 into #4`; an undo says `undid changeset N`. The dry run still
shows every posting, before/after VAT fields, month result, dependencies and
the apply line.

### Practice script transcript

`docs/user/practice/run-trial-practice-month.sh` prints each case heading, the
command it runs and the command's message or output, so the script's stdout is
readable as the trial's walkthrough. It keeps every figure and output check and
still exits non-zero on any failure.

## Decisions

- **Different documents are not merged in the first version.** An invoice and
  its credit note are two accounting documents: merging them into one voucher
  would erase the credit note as its own document and could hide the credit
  note's evidence and obligation behind the invoice. Two receipts of one
  purchase are likewise two source documents; if they are duplicates, the
  mistake is voided or corrected in its own document, and if one purchase has
  several lines or receipts, it is captured as one voucher with lines rather
  than merged after the fact. A document is the permanent unit of evidence and
  history, so merge stays limited to live parts of one document (split parts,
  an edited replacement). The refusal stays a named `VOUCHER_STATE_CONFLICT`
  and the guide explains that merge joins parts of one document.
- **Local time is Finnish local time**, formatted by the same hand-written EU
  rule the program uses for dates and notes, to the second. The stored JSON
  times stay UTC/RFC 3339 unchanged.
- **Content comes from the journal, not a new table.** History and changes
  read the exact before/after voucher bodies already stored by the journal and
  render only textual differences in text mode; no journal schema changes and
  no new stored data.
