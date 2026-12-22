# Which municipality was the workplace in when the trip began?

Esimerkki Oy’s director works regularly at two offices. The first is recorded
in Helsinki, the second in Helsingfors. Keep accepting both names, but show
**091 Helsinki / Helsingfors** for both. Refuse to record the second as a
secondary workplace. Ask the director whether it is another regular workplace.
If so, a trip from home to that office earns no tax-free travel or lodging
under the secondary-workplace rule. An existing entry must not let the same
trip through after upgrade.

## Product owner's decision, 2026-12-22

Approved with cuts. Where the text below differs, this section wins.

1. **Bundle the official list; accept Finnish and Swedish names.** Approved. The
   municipality **code is stored** with the recorded workplace, next to the name
   the user gave, and the comparison uses codes.
2. **No structures or guidance for municipality mergers.** They are too rare. Ship
   one current list, not dated editions; no trip-year comparison, no continuity
   check across editions, no flags for partial transfers, and no separate error,
   question or guide text for mergers. A changed workplace is recorded with the
   ordinary dated corrections of the register.
3. **A Finnish and a foreign workplace together work;** two foreign workplaces are
   not compared, and the program says so. Approved.
4. **Existing registers are not converted.** An old entry without a code is resolved
   from its name when it is used. Finding unclear old entries in advance belongs to
   `aggountant doctor` (`cli-doctor-command`).

## Decisions for approval

1. **Ship the official list and keep accepting names.** Use Statistics Finland’s
   Finnish and Swedish names offline, not an online address search or a list of
   aliases we maintain. Keep the name with the place and the resolved code
   with the dated workplace entry. A code alone is hard to check; a permanent
   code on an address can outlive the municipality.
2. **Use the trip’s start date, not the date of entry or payment.** Keep old
   editions. If a merger invalidates an entry, stop and ask for the new facts
   from the change date. Do not silently change a person’s workplace role or
   carry last year’s list forward.
3. **Support a Finnish and a foreign workplace together.** Require the user
   to identify the foreign country. Do not reject all foreign offices or
   compare foreign spellings. Defer pairs of foreign workplaces: the first
   version cannot establish their local boundaries reliably.
4. **No conversion of existing registers.** Resolve clear names when needed;
   ask only about unresolved or contradictory records. Never guess a typo or
   rewrite a past approval. This avoids a database migration and a compulsory
   review of every person on upgrade.

## What the claimant sees

**Another municipality.** Esbo resolves to Espoo, `049`. Against `091` the
location test passes. The user must still confirm regular work at qualifying
premises and which office is primary. Secondary status permits travel and
reasonable lodging, not a daily allowance. The governing rules are in the
[Tax Administration’s VH/630/00.01.00/2026, §§3.2, 4.1–4.3 and 11.1][tax].

**A typo.** For `Helsinkki`, refuse with `MUNICIPALITY_UNKNOWN`:
“Office west: no unique Finnish municipality for 2026. Check the Finnish or
Swedish municipality name, not the postal district. If the office is abroad,
confirm its country and locality.” Do not save an invalid new place. For an
old one, keep the draft, withhold the affected trip’s calculation and ask
which municipality the address was in on the trip date. `Tampereen kaupunki`
needs confirmation as Tampere or Tammerfors (`837`), not suffix stripping.

**Abroad.** Esimerkki Oy’s Helsinki and Stockholm (`SE`) offices pass the
geographic test in either order. Stockholm and Göteborg do not get an
automatic decision: explain that comparison of two foreign workplaces is
unsupported, not that reimbursement is unlawful. Never infer a country from
an unfamiliar name or from the trip’s per diem destination. Åland is domestic:
Mariehamn is `478`, not a foreign office.

**A merger.** Suppose the director’s primary office was in Mäntyharju (`507`)
and a secondary office in Pertunmaa (`588`). [On 1 January 2025, Pertunmaa
joined Mäntyharju][changes]. With the respective editions, a trip beginning
31 December 2024 passes the location test even if entered in January; one
beginning 2 January 2025 cannot use the old secondary entry. Ask whether both
are now regular workplaces. If confirmed, end the secondary entry on
31 December and record the other regular workplace from 1 January under
`507`. An unaffected third office in Espoo can remain secondary. This is the
pattern in [§4.1, example 21][tax], not a promise of historical travel rates.

## Technical appendix

### Reference data and maintenance

Use Statistics Finland’s classification service, not a spreadsheet parser.
I checked the [Finnish JSON][fi] and [Swedish JSON][sv] for `kunta_1_20260101`
and repeated the requests for [2027][next]. Each year returned 308 matching
codes, 171,785 and 173,248 bytes respectively. Join `code` to
`classificationItemNames[].name` by code and requested language, never row
position. Trimming yields 114 differing name pairs and 422 distinct lowercase
keys; the two years’ triples match. A compact UTF-8 JSON array of sorted
`["091","Helsinki","Helsingfors"]`-style rows takes 9,216 bytes per year.
The [2026 workbook][xlsx] is an alternative cross-check (76,683 bytes;
columns A/B/C are Finnish name/code/Swedish name).

[Statistics Finland’s terms][terms] allow adaptation and public, including
commercial, redistribution under [CC BY 4.0][cc]. In the data and distributed
notices credit Statistics Finland, link the edition, source and licence,
retain supplied notices and identify edits (language join, trimming, sort,
column selection). Do not present the data as licensed under the code licence.

Bundle `crates/domain/data/fi-municipalities.json` beside the travel rates,
with edition IDs, retrieval dates, source links and rows. No network at build
or runtime. Start with 2026 and 2027, matching the travel table. Each autumn
the travel-data maintainer checks the next edition, reviews the official
change notes as well as the code/name diff, and adds a reviewed edition in
the annual rates PR. Test coverage of every rate year even when rows match.
Keep earlier editions. Missing required year: `MUNICIPALITY_YEAR_MISSING`,
“2028 municipality list unavailable; update aggountant or request this edition.”
No nearest-year fallback. Historical register comparisons outside coverage
need another verified edition; test the merger with a small two-year fixture.

### One comparison, two times

- `claimant place add` still takes `municipality` as text. Accept a unique
  listed name across bundled editions (places have no validity date); compare
  after trimming and Unicode lowercasing only. Preserve accents and leading
  zeroes. For `478` also index the Finnish part of the published combined
  label `Maarianhamina - Mariehamn`. Reject ambiguous keys. Accept foreign
  input explicitly as `SE:Stockholm` with a nonblank locality; reuse the
  travel country validator, excluding `FI` and `AX`. Keep this text in
  `claimant_place.municipality` in `pii.sqlite`.
- On a new primary or secondary assertion, resolve against `valid_from`.
  Store the derived three-digit code and edition year, or confirmed foreign
  country, in the existing `claimant_fact.entry` workplace JSON. Display the
  resolution for confirmation. No second user-supplied code to reconcile.
  Omit absent fields when serializing old facts so their digest is unchanged.
  Old free text alone never establishes foreign status, even if it looks
  tagged; require a confirmed new assertion. For legacy domestic pairs use
  exact unique names in the comparison year; refuse a name that changed
  identity across editions. History and dated views remain readable.
- Replace `same_municipality` in `workplace.rs` with one domain check. On
  add/correct check both entry orders at the start of the overlap and each
  covered January boundary through the inclusive end or latest bundled year.
  Do not require future editions for an open end. At `trip_snapshot`, check
  each participating secondary (start or destination) against the primary
  in force, including legacy facts. Never skip a missing place or primary.
  This covers `claimant snapshot`, computation and draft review; recheck at
  approval per [ADR-11 §3](../../docs/site/adr-11-expense-claim.md). Use the
  Finnish local start date already supplied by `travel/fi`, even across New
  Year. `as_known_at` selects recorded evidence, not the classification year.
  Include resolved identities and edition in snapshot evidence separately
  from the register digest. Leave sealed snapshots untouched.
- Require continuity of code and name through intervening editions. A retired
  code, reassignment or uncertain boundary needs confirmation, not a guessed
  successor. Flag affected municipalities in edition metadata for partial
  transfers (see [Savonlinna–Enonkoski][changes]); surviving codes alone
  cannot locate a building. Require a dated confirmation after that boundary
  for affected older entries, including undated legacy identities. Equal codes
  retain `SECONDARY_WORKPLACE_INVALID`, naming the code and `regular_other`.
- For a real boundary change add a distinct place **without** `replaces`:
  replacement makes the old ID unusable even for a newly entered earlier
  trip. Use `claimant correct` to shorten the original fact and `claimant add`
  for the new interval. For an actual typo use `replaces`, correct the linked
  facts and update draft references; never drop the role and let the office
  default to a special site. Reuse Ledger writes and the expense-claim
  skill’s confirmation flow. No geocoder, global locality table or bulk fix.

### Implementation and acceptance

1. Import and validate the editions (unique three-digit codes, matching
   language sets, no conflicting aliases). Test `091`, `049`, `478`, whitespace,
   misspellings, missing years and the merger and partial-transfer cases.
2. Wire the domain check into writes and snapshots. Test both insertion
   orders, corrections, cross-year open entries, foreign cases above and a
   secondary without a primary. Reopen a synthetic pre-upgrade SQLite store:
   history and digest unchanged, bilingual false positive blocked, correction
   visible only from its recording time, failed writes append nothing.
3. Update stdin help, the expense-claim skill and both user guides together.
   Exercise CLI JSON refusals and draft review: no affected travel or lodging
   awarded, no approval, unrelated receipts still usable.

**Limits of verification.** The guidance establishes circumstances at travel
but I found no explicit rule for a trip spanning a merger at midnight; start
date follows ADR-11. I could not verify a general foreign municipality mapping,
a guaranteed annual publication date or a workplace’s parcel from these lists.
The historical example uses the published change notice, not a tested 2024
rate or classification import. No production register was inspected.

[tax]: https://www.vero.fi/syventavat-vero-ohjeet/ohje-hakusivu/48013/tyomatkakustannusten-korvaukset-verotuksessa7/
[changes]: https://stat.fi/fi/luokitukset/kunta/kunta_1_20260101
[fi]: https://api.stat.fi/classificationservice/open/api/classifications/v2/classifications/kunta_1_20260101/classificationItems?content=data&meta=max&lang=fi&format=json
[sv]: https://api.stat.fi/classificationservice/open/api/classifications/v2/classifications/kunta_1_20260101/classificationItems?content=data&meta=max&lang=sv&format=json
[next]: https://stat.fi/fi/luokitukset/kunta/kunta_1_20270101
[xlsx]: https://stat.fi/fi/luokitukset/tupa
[terms]: https://stat.fi/en/about-us/get-to-know-statistics-finland/legislation/terms-of-use
[cc]: https://creativecommons.org/licenses/by/4.0/
