# Round 1: the year-end document of a small company

The document (tilinpäätös) that a small limited company signs, files with the
Trade Register and keeps for ten years. Three people read it: the entrepreneur
who has to dare to sign it, the accountant who checks it, and a bank or an
authority looking for one figure.

Open `index.html` in a browser; it is one self-contained file. Switch direction
with the picker or keys `1`–`3` and `←`/`→`. "Yhtiö" changes the example,
"Vaihe" goes between the draft and the document ready for signing, and
"Tulosta" prints the document without the prototype's controls. The address
keeps the choice.

Worth comparing first:

- the draft of the long example: `?v=1&s=2&at=luonnos`, `?v=2&s=2&at=luonnos`, `?v=3&s=2&at=luonnos`
- the finished short example: `?v=1&s=1`, `?v=2&s=1`, `?v=3&s=1`

## Directions

| # | Direction | The reader meets first | Notes | Explains | Draft | When it wins | Its cost |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Tasekirja | A cover, then one statement per page | Numbered at the back; a "Liite" column points to them | Nothing | A checklist page before the cover | An accountant or bank expects the usual form | Most pages for a short document (5, against 3 and 4); the reader turns pages between a figure and its note; the owner gets no help |
| 2 | Rinnalla | The company and the income statement at once | In the margin, left of the red line, beside the figure; tables under the balance sheet | Only through the notes | Each question sits in the margin beside its figure | A figure and what qualifies it are read together, and an open question shows what it affects | Small print in the margin; a long note stretches the rows beside it, most visibly in the draft; notes are not in the decree's order |
| 3 | Selitys | The result in large type and three sentences | After the statements, under plain questions with the statutory name below | Every main row in a sentence | An interview: question, what the books show, why it is asked, an example answer | The owner reads the statements alone and has never done it before | Longest for a larger company (8 pages); the sentences become part of a public, signed document, and somebody has to answer for their wording every year |

The statutory rows, their order and names, the figures, the notes and the
signatures are the same in all three. A check compared every row, figure and
note text of both examples against the shared data in each direction.

## Recommendation

**Rinnalla, with the questions worded as in Selitys.** The note beside the
figure serves all three readers, and in the draft it shows the owner what an
answer changes. What makes a person dare to sign is understanding the questions
before signing, so the "why it is asked" and the example answer from Selitys
belong in the draft. I would leave the row explanations out of the finished
document: they are not required, they would be filed publicly, and they do not
age well over ten years.

Choose Tasekirja if the document should look like what accounting firms send.
It is also the simplest to build.

## Examples

Both are invented. They share the project's example Business ID.

| `s` | Company | Follows | Turnover | Result | Balance sheet total | Equity |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | Esimerkki Oy, one owner, no employees | Micro-undertaking rules | 80 000.00 | 48 288.00 | 78 460.00 | 74 788.00 |
| 2 | Esimerkkipaja Oy, workshop with loans and an auditor | Small-undertaking rules | 1 124 612.75 | −87 869.29 | 469 532.87 | −41 427.39 |

Printed length on A4, including the list of books on its own last page:

| | Tasekirja | Rinnalla | Selitys |
| --- | --- | --- | --- |
| Short, ready / draft | 5 / 6 | 3 / 3 | 4 / 6 |
| Long, ready / draft | 7 / 8 | 5 / 6 | 8 / 8 |

## The draft

A draft marks each open item with a number and one of four words: *Puuttuu*
(missing), *Vastaa* (only a person knows), *Tarkista* (the program has a value
to confirm) and *Tee* (something must be done outside the document). The person
answers the agent by number; the page itself takes no input. An answer of "no"
adds nothing to the document. The answers should be stored as the
voucher that supports the note (liitetietotosite, Accounting Act 2:5 a).

There are no signature lines before every item is settled, so a printed draft
cannot be signed by mistake.

## What the law requires

"PMA" is Government Decree 1753/2015, "KPL" the Accounting Act 1336/1997, "OYL"
the Limited Liability Companies Act 624/2006.

| Content | Required of | Source | In the prototype |
| --- | --- | --- | --- |
| Balance sheet, income statement, notes | All | KPL 3:1.1 | Both examples |
| Previous year beside every item | All | KPL 3:1.2, PMA 1:1.2 | Both; a row used in only one year shows 0,00 |
| Income statement by nature, Annex I | Micro may leave out the lettered sub-items | PMA 2:1, 4:1 | Short form in example 1, full in 2 |
| Balance sheet, Annex V | Micro may use a condensed form, but equity is itemised and current liabilities shown | PMA 2:4, 4:2 | Condensed in 1, full in 2 |
| Which rules were followed; changes in equity; the board's proposal | All limited companies, by the signatures unless shown elsewhere | PMA 1:1.5 | Both |
| Accounting principles that are optional | When the presumptions do not hold | PMA 3:1 | Depreciation, example 2 |
| Exceptional items | When material | PMA 3:2 | Example 2 |
| Events after the year and their significance | When material | PMA 3:3 | Example 2 |
| Revaluation reserve | When assets were revalued | PMA 3:4 | Neither has any |
| Fair values | Small only; micro is exempt | PMA 3:5, 4:4 | Neither has any |
| Debts due after five years | When there are any | PMA 3:6 | Example 2 |
| Collateral by type, commitments off the balance sheet | When there are any | PMA 3:7 | Example 2 |
| Parent company | When in a group | PMA 3:8 | Neither has one |
| Loans to the board and managing director | When there are any, whatever the amount | PMA 3:9 | Example 2 |
| Related-party transactions on unusual terms | When material | PMA 3:10 | Example 2 |
| Average number of employees | Always | PMA 3:11 | Both |
| Own shares | When bought or sold | PMA 3:12 | Neither has any |
| Other information for a true and fair view | Small; a micro company's list is complete without it | PMA 1:3, 3:13 | Going concern, example 2 |
| Equity with capital loans added | When additions are used in the calculation | OYL 20:23 | Example 2 |
| Date and signatures of the board and managing director, within four months | All | KPL 3:6, 3:7 | Both |
| Auditor's entry | When audited | Auditing Act 1141/2015, 3:4 | Example 2 |

**The list of accounting books is not part of the financial statements.** Every
company must have it (KPL 2:7 a) and keep it for ten years (2:10), but the
Accounting Board's statement 2155/2026 says it need not be attached or even
mentioned, though it may be. It comes here after the signatures, on a page of
its own that says so, so it can be left out of the filed copy.

## Decisions for the next step

1. Which direction to continue from.
2. Whether the list of books travels in the same file. I recommend a separate
   file: the filed copy is public, and the list tells where the records are.
3. Whether a finished document may contain explanations that the law does not
   ask for. I recommend no.

Choices made in the round without asking:

- *Osakepääoma* stands for the decree's "Osake-, osuus- tai muu vastaava
  pääoma". It picks the alternative that fits a limited company; the row data
  has the full wording.
- Group totals are written as "… yhteensä" rows (PMA 2:6 allows subtotals).
  Long-term and current receivables and liabilities are separate groups.
- The rows use the row data's sentence case, although the decree prints the
  main subtotals in capitals.
- Statutory references appear only in the draft.
- Paper is black on white with a black margin line, as in the payslip.

## Facts the document needs that the program does not have yet

Registered office, the board and managing director, the auditor, collateral,
commitments, loan repayment schedules, number of employees, and the written
answers. The draft is the place where they are collected. The product must
return every subtotal itself; this prototype adds them in the page.

For iXBRL, each figure is text in one table cell, with sign and thousands
separators in the text. Rinnalla is the one to watch: on a phone its table rows
become a grid, so table roles are written into the markup.

## Checks

All 48 combinations (3 directions, 2 examples, draft and ready, 390 and
1440 px, light and dark) were opened in Chrome: no sideways scrolling, clipped
text, dead links, console errors or network requests. All 12 documents were
printed to A4 from both themes, the pages were looked at, and the two themes
print the same: no statement breaks across pages, no table header is left
without rows, and the proposal and the signatures stay on one page. The balance
sheets balance, the result agrees between the statements, and the equity table
agrees with the balance sheet. Keys, clicks, the choices and reloading were
tried. Safari, Firefox, a screen reader and a paper printer were not. The
picker is verbatim from the `prototype` skill.

## Sources (read 28.12.2026)

1. [PMA 1753/2015](https://www.finlex.fi/fi/lainsaadanto/2015/1753), chapters 1–4 and Annexes I and V, consolidated text from Finlex open data.
2. [KPL 1336/1997](https://www.finlex.fi/fi/lainsaadanto/1997/1336), chapters 2 and 3, consolidated text from the same source, dated 16.6.2026; later amendments were not checked. Size limits from the amending [Act 605/2024](https://www.finlex.fi/fi/lainsaadanto/saadoskokoelma/2024/605).
3. [OYL 624/2006](https://www.finlex.fi/fi/lainsaadanto/2006/624), 13:2, 13:5 and 20:23.
4. [Auditing Act 1141/2015](https://www.finlex.fi/fi/lainsaadanto/2015/1141), 3:4.
5. [Accounting Board statement 2155/2026](https://kirjanpitolautakunta.fi/-/kpl-2-7a-n-mukaisen-kirjanpidoista-ja-aineistoista-laaditun-luettelon-ja-tilinpaatoksen-valisesta-yhteydesta).
