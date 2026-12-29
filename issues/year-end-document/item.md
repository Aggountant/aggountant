---
created: 2026-12-28
updated: 2026-12-29
type: feature
status: open
priority: high
related: ['@year-end-income-tax']
preparation: ready
lane: year-end
lane_seq: 30
---

# The year-end document: statements, notes and signatures in one file

## Description

The year close ends in figures and a JSON archive. The document a company signs, files and keeps is still written by hand from those figures. The program should produce it: income statement, balance sheet with the previous year, notes, the board's proposal for the result, date and signatures, in one self-contained HTML file that prints well and can later carry iXBRL tags.

The look and the way the notes are asked for are chosen from a prototype before anything is built.

## The chosen look

From [round 1](prototypes/round-1/README.md), chosen on 2026-12-29:

- **The draft follows Selitys:** result and position in plain language, and every open point as an interview question with what the books show, why it is asked, and an example answer.
- **The finished document follows Tasekirja:** a cover, one statement per page, notes numbered at the back in the decree's order with a "Liite" column pointing to them, then the board's proposal, date and signatures. It holds no explanations that the law does not ask for.
- **The list of accounting books is a separate file,** because the filed document is public and the law does not require the list in it.

## Acceptance criteria

- [x] A prototype round is made and one direction is chosen.
- [ ] A plan beside this issue says where company facts and answers are kept, which commands produce the draft and the document, and how the work is divided into slices.
- [ ] One command gives the draft at any time during the year close, before anything is sealed. It changes nothing in the books.
- [ ] The draft lists every open point by number with one of the four words *Puuttuu*, *Vastaa*, *Tarkista* and *Tee*. An answer is given through the agent, is kept with who gave it and when, and appears in the next draft. "No" is an answer and adds nothing to the document.
- [ ] A note that can be derived from the books is derived. A fact the program does not have is asked for, never assumed.
- [ ] Every note in PMA 1753/2015 chapter 3 that can concern a micro or small company is derived, asked about or refused by name. The same holds for what PMA 1:1.5 and KPL 3:6-7 require.
- [ ] The finished document cannot be made while a point is open. A draft has no signature lines and says on every printed page that it is a draft.
- [ ] Every figure comes from the statement rows the close computes. The page adds nothing up itself, and the document's figures agree with the archived statements to the cent.
- [ ] Both are one self-contained HTML file with no script or network use, readable at 390 and 1440 px, that prints on A4 without a statement, table or signature block breaking badly.
- [ ] The two example companies of the prototype are the tests: the short one and the one with loans, collateral, an auditor and negative equity.
- [ ] The guide in both languages and the year-close skill describe the draft, the questions and the finished document.

Not part of this issue: signing and what it seals, iXBRL tags, the distribution of profit after the general meeting, the tax return.
