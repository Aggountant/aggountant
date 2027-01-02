# Payslip review follow-ups

All four follow-ups of the payslip review are fixed without changing any wage
figure, calculation or voucher behaviour. The file name now depends on both the
calculation and the facts shown, an unreadable home profile is refused by file
name, and the privacy checks require valid check digits while recognizing
lowercase and grouped identifiers. The guide, `--help`, error catalogue,
`tuntipalkka` skill and changelog describe the behaviour.

## What was built

- **Pay reference vs account number (point 1).** IBAN-shaped text is refused
  only when its IBAN check digits hold (mod 97), and a valid account number is
  recognized even when a suffix is attached to it. The text must start with the
  country code of a country that issues IBANs, at that country's length, and the
  end of a word followed by a number is not an account number. A pay reference
  such as `PR20270108AINO01` and an address such as
  `Esimerkkikatu 63 00100 Helsinki` therefore get their payslip. A reference that is or
  contains a real account number is still refused, without echoing the value,
  and the message says it contains a bank account number (a valid IBAN) and to
  use a payment reference that is neither an identity code nor an account
  number.
- **Lowercase and grouped identifiers (point 2).** Valid personal identity codes
  and IBANs are recognized in lowercase and with spaces or hyphens between
  groups, including `010190-900p`, `010190900P`, `010190 - 900P`,
  `010101-A-123N`, `tili fi21 1234 5600 0007 85`, `FI 21 1234 5600 0007 85`
  and `FI-21-1234-5600-0007-85`. Personal identity codes must pass their date
  and check-character validation and IBANs their mod-97 check, so ordinary
  dates, phone numbers, Business IDs and the checked-in `PR20270108AINO01`
  reference are accepted; a separatorless code also needs a word boundary so a
  phone number cannot borrow the first letter of the next word.
- **No silent replacement (point 3).** The payslip file is named
  `<pay reference>-<calculation id>-<facts id>.html`. The calculation id still
  names the wage calculation and remains in both the file name and footer; the
  facts id is the hash of the rendered facts. Changing only the employee name,
  employment start or another shown fact writes a new file and keeps the
  earlier one, while the same input still gives the same file. No page figure
  changed.
- **Unreadable home profiles (point 4).** The wage and Vero profile readers now
  distinguish a missing file from an unreadable or invalid one. An existing
  bad profile is refused as `PAYSLIP_PROFILE_INVALID` with a message naming
  `.aggountant/tulorekisteri.json` or `vero-filing.json` and saying to fix or
  remove it; it is no longer skipped into a missing Business ID error. The new
  code has matching fi/en entries in the error catalogue.
- **Correction note.** Both guide languages, `--help` and the `tuntipalkka`
  skill state that for a corrected payment the replaced payment must be left out
  of `year_totals_before` for the year's totals on the page to be right.

## How it was verified

- Domain unit tests for the payslip cover valid and invalid forms in both
  directions: identity codes in lowercase, spaced, hyphen-grouped and
  separatorless forms, IBANs contiguous and grouped with spaces or hyphens and
  with a suffix, and ordinary dates, phone numbers, Business IDs and the
  example reference accepted.
- The payslip CLI tests cover the accepted `PR20270108AINO01` reference, the
  refused real-account reference with its reason and next step, all reviewed
  lowercase/grouped sensitive variants refused without echoing, ordinary text
  accepted, same input giving the same file, corrected-wage and changed-facts
  files keeping the earlier ones, and unreadable wage and Vero profiles naming
  their file.
- `explain` unit tests hold both error-code tables in step, and the full local
  gate `scripts/ci-local.sh` passed formatting, clippy, cargo-deny, builds and
  tests on stable and MSRV 1.89.0, and `scripts/check-user-guide.sh` including
  the site build and practice month.
- One focused review by `gpt-6-astra` call `2dab1f3a5bbd418ba894a481ffe39ea4`
  is recorded in [review.md](review.md), its assessment in
  [assessment.md](assessment.md); all three confirmed findings were fixed in
  `a03dae7a` and the model performance receipt is
  `2027-01-02-llm-review-payslip-review-followups`.

## What was not verified

- No live authority service or real company home was touched; the changes are
  local rendering, validation and file naming only.
- The review did not re-run on the follow-up fix commit; the fixes were checked
  with focused regressions and the full local gate.
- The rendered page was not visually re-inspected because no layout, style or
  displayed figure changed; only the file name and validation/refusal paths did.

## Decisions for later review

- **Country-length prefix check for IBANs rather than every prefix.** The first
  fix checked only token boundaries, which missed an account number with a
  suffix (`FI2112345600000785202701`). Checking every prefix length would make a
  legitimate long reference that passes one mod-97 check likely enough to
  refuse. Checking only the prefix at the country's IBAN length closes the
  suffix hole while keeping arbitrary references out of the check. A full-token
  fallback for other country codes was removed after the pull request review,
  because about one ordinary address or reference in a hundred passes mod 97.
  For the same reason a header that starts inside a word must be unbroken:
  a street ending in `tie` otherwise looks like an Irish account
  (`Mallitie 26 00100 Helsinki Suomi`). The alternative was a shape check or no prefix
  check; shape alone was the original bug.
- **Validate personal identity codes instead of refusing every HETU-shaped
  string.** A shape-only check refused ordinary phone numbers such as
  `040123-4567`. Validating date and check character catches the reviewed
  lowercase/grouped codes while accepting dates, phone numbers and Business
  IDs. A mistyped check character is not treated as an identity code; the
  alternative was to keep refusing every shape, which conflicts with the
  ordinary-text requirement.
- **Two-part file identity rather than a warning or a replacement notice.**
  Extending the existing calculation id with the shown facts would make the
  calculation id change when only a name changes. Adding a separate facts id
  keeps the calculation id meaningful, guarantees the earlier file stays, and
  is deterministic for the same input. The alternative was to overwrite and
  print that a file was replaced, which still loses the earlier payslip.
- **New `PAYSLIP_PROFILE_INVALID` error code.** Reusing `PAYSLIP_INPUT_INVALID`
  would misdescribe a home-state problem, and reusing a profile configuration
  error would hide that the payslip could not read a file. The new code is
  documented in both languages and tested through `explain`.
- **Both profile readers run whenever `--payslip` is used.** An unreadable
  profile is refused even when the input supplies the Business ID and contact
  explicitly, because silently ignoring a broken home file is the failure this
  follow-up closes. The alternative was to ignore unreadable profiles unless
  their facts were needed; that would leave the broken file invisible in some
  runs.
