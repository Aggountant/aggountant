# Assessment: sealing at posting and the Accounting Act

| Finding | Evidence | Classification | Outcome |
|---|---|---|---|
| Period guide generalizes the next-open-period rule | Both former period-guide paragraphs reasoned from filed VAT, although the ledger refuses changes in a sealed period even before filing. The Accounting Act does not name internal closing as a preservation trigger. This is reachable whenever a user notices a mistake between close and filing. | CONFIRMED | FIX in this slice |

## Pull request #34 maintainer review

Checked against `origin/main...HEAD` before applying the fixes.

| Finding | Evidence and outcome |
|---|---|
| 1. Unconditional explanation in `SOUL.md` | **Confirmed, fixed.** The instruction labeled the restrictions product rules without telling the agent what to say after reporting. The revised instruction distinguishes the product's rules from the statutory prohibition and names all three triggers for the records in question. |
| 2. Missing opening in `SOUL.md` | **Confirmed, fixed.** The diff removed the opening list but kept the approval paragraph's reference to those acts. The section opens with seal, close and send again, followed by the explanation. |
| 3. Bookkeeper wording | **Confirmed, fixed.** The diff removed the explicit no-edit rule in both languages and left the English correcting voucher without a stated purpose. Both versions now say that sealed vouchers are not edited and that a mistake is corrected by a new voucher that refers to the original. |
| 4. Open period in the correction task | **Confirmed, fixed.** Step 2 already requires an open period for the correction. The introduction now refers to the period of the original voucher. |
| 5. Signing and the source of the legal rule | **Confirmed, fixed.** The diff treated signing as an example. [Accounting Act 2:7(2)](https://www.finlex.fi/fi/lainsaadanto/1997/1336) names preparation, the relevant filing, and release of an interim statement or similar document. Chapter 3, section 7 requires dating and signing. The [Accounting Board's guidance of 20 April 2021](https://kirjanpitolautakunta.fi/-/kirjanpitolautakunnan-yleisohje-kirjanpidon-menetelmista-ja-aineistoista-20.4.2021), §4.4.2, explains that for this rule the statements count as prepared when signed in accordance with that section. Its §3.1 discusses direct corrections within the applicable deadlines; it does not override the prohibition once triggered. The guide now attributes each point to the relevant provision or guidance section. |
| 6. Patch seams | **Confirmed, fixed.** The changed paragraphs had a dangling line in English and several prose lines extended by inline URLs. Rewrapped the paragraphs and moved long external URLs into Markdown link definitions. |
| 7. Link placement and labels | **Confirmed, fixed.** The Act and Board links were parenthetical citations and the periods link did not name the destination heading. The source links now sit on their names, and the periods links name the destination section in both languages. |
| 8. Issue left open | **Confirmed, fixed.** The diff added the issue as `untriaged`, and the two prior commits use `Refs-Issue`. The branch closes the issue with a resolution and carries the result. |

## Simplicity

The guide keeps the full legal explanation and sources on the existing sealing page. The task, period, and bookkeeper pages distinguish the product's behavior where the reader encounters it. The shared agent role uses one explanation for all bundled skills rather than adding task-specific rules. No alternate workflow, new ledger state, or future feature is introduced.
