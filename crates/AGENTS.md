# crates/ — rules the code does not show

The crates are the description of what aggountant does. This file and the
`AGENTS.md` in each crate hold only what reading the code would not tell you:
the boundaries a change must not cross and the reasons for them. They replace
the architecture, decision and ADR pages that were written while the system was
designed; those pages predate this repository's public history.

Many code comments still cite `candidate.md §N`, `ADR-N` or `D-NN`. A pending
ADR is in `docs/site/`; any other cited page no longer exists, and the rule it
carried is in these `AGENTS.md` files. When you edit such a comment, write the
reason inline instead of the citation.

## Layers and the one write path

Dependencies point down. `model` depends on nothing; `wire` and `domain` only on
`model`; `ledger` on those three; `broker` (the edge: adapters, outbox, vault)
and `import` sit beside `ledger`; `process` builds on `ledger` and `broker`; the
`cli` binary is on top. The direction is the design: an upward or sideways
dependency is a design change, not a refactor. `crates/cli/tests/layering.rs`
enforces the allowed edges and keeps the store ports inside `ledger`. `vero-vat-api-mock` is a test
and local-development double, never a production path.

- **`ledger` is the only way to change the books.** The CLI primitive
  (`voucher seal`) and a workflow effect reach the same Ledger service. The
  store traits are `pub(crate)` inside `ledger` so nothing else can write
  records directly; keep them that way. `process` writes through the Ledger,
  never to a store.
- **`domain` is deterministic law and never guesses.** Pure functions, no I/O.
  When a fact is missing or a treatment is ambiguous, the Domain refuses with a
  machine-readable code; interpreting the situation is the agent's work. A user
  approval does not override the law (for example, non-deductible VAT stays
  non-deductible however it is approved).
- **The CLI makes no domain decisions.** It is one thin primitive per command
  with `--json`, structured stdin input instead of long flag lists, no
  interactive prompts, and `error_code` / `error_kind` / `message` on every
  failure so a skill can branch on the code (`/ai-first-cli-canon`). The
  employee form and reveal are exceptions: require both terminal streams
  and use the alternate screen to keep raw HETU and IBAN out of ordinary
  command output and agent conversations by accident. Drafts have neither
  field. This is not a boundary against a program running as the same user;
  the register is not encrypted.
- **Skills compose, the program enforces.** A skill must not keep its own copy
  of a calculation, validation or state machine. Skills are built on one shared
  bookkeeping-assistant role (`skills/aggountant-init/SOUL.md`) plus a short task
  description per skill; the installer ships the role with every skill instead
  of copying it.

## Runs (process)

- **A Run exists only for the program's own irreversible outside act,** such as
  a filing to an authority or a payment. A step someone else decides (the user
  paying from the bank, the Incomes Register answering, a customer paying a
  rebilled invoice) is recorded as a fact, and the state is derived from the
  facts each time it is asked. A Run that waited for another party's act would
  sit open for weeks and show unfinished work after the matter was settled
  elsewhere, which is how VAT runs were left hanging. An expense claim
  therefore has no Run; its Incomes Register filing stays the `file-wage` Run.
- **aggountant owns the Run, the agent drives it.** The Run's durable state, its
  journal and every ledger mutation are written by the program; the agent
  proposes, answers gates and triggers, but never mutates state itself. A Run's
  status is derived from its effects' states; there is no separate status field
  to keep in sync.
- **A Run does not start another Run.** A heavy stateful sub-process is its own
  Run (`close-year` does not open `close-period` runs; a close that needs a
  fresh receipt hunt runs `hunt-receipts` separately). Composing Runs needs a
  decision first, because shared state, partial-failure propagation and
  cancellation are not designed.
- **Effects are not transactional with each other.** A partial success parks
  the Run in `NeedsAttention`; it is never reported as plain failure (which
  would hide an irreversible success) or as success with warnings.
- **An external call whose result is unknown is `OutcomeUnknown`, not failed.**
  The intent is recorded in the outbox before the network call, and an unknown
  outcome is reconciled from the remote side, never answered with a blind
  resend. A retry of the same payload keeps its effect key; a changed payload
  gets a new one.
- **An approval binds the bytes that leave.** A preview gate stores the hash of
  the approved payload and the transmitted bytes must hash to it.
- The VAT check before first dispatch is not a double-send guarantee. The Tax
  Administration takes time to process returns (usually about half a day before
  they show in OmaVero); the API status service's lag has not been tested. If the
  original may have filed, do not approve in a restored copy: check OmaVero
  first and allow for the delay.
- **`run_id` is not authority.** Writes into a `Closing` period are accepted only
  against the in-memory `ClosingAuthority` capability (no `Serialize`, no public
  constructor); a `--run-id` argument is never enough.
- An open obligation blocks `close-period` for its period; closing a Run never
  drops obligations.

## Dates and times

- **Instants are written only through `model::Instant`.** Its `Display`
  (`+00:00`), serde (`Z`) and `to_whole_seconds_z` reproduce, byte for byte,
  the RFC 3339 text the chrono build wrote into sealed vouchers, journals, the
  fiscal store, the outbox and authority payloads: 0, 3, 6 or 9 fractional
  digits. jiff's own `Timestamp` output picks the fewest digits of any count, so
  a `jiff::Timestamp` must never reach a stored or sent value through its own
  `Display` or serde. `crates/model/tests/it/time_golden.rs` pins the forms; a
  change in its expected strings is a format break, not a fixture update.
- **`model::Date` is the one strict date parser.** jiff alone accepts
  `2026-1-5` and `2026-01-05T00:00`; parse user and outside input through
  `Date`, and use `jiff::civil::Date` only for arithmetic on dates already
  parsed.
- **Finnish local time is the hand-written EU rule in `domain::bank_days`, not
  a time-zone database,** so the static binary carries no tz data. If the law
  changes, bundling Europe/Helsinki into jiff is a contained change.

## Integration tests

- **A crate's integration tests are one binary.** A new test file goes into
  `tests/it/` and is declared in `tests/it/main.rs`; run one with
  `cargo test -p <package> --test it <file>::`. Cargo links each file
  directly under `tests/` as its own binary, and those links were most of the
  test step's build time. A file left there still runs, only slower; it does
  not fail. The two exceptions keep their own binary because CI and these
  instructions name them: `cli/tests/layering.rs` and `wire/tests/golden.rs`.
- **The tests of a crate share one process.** They run as threads, so a
  test must not change process-wide state (environment variables, the
  current directory, a panic hook) or use a fixed port or path; use a
  temporary directory and port 0. A test that truly needs its own process
  stays its own binary next to `it`, with a comment saying why.

## Scope that is decided

- **One trusted user, one company per data home.** Several companies are kept in
  separate repositories and homes. Do not add a `company_id`, home binding or
  company switcher: a single experiment did not justify an identity subsystem,
  and legal company identity is modelled only when a concrete function (for
  example an authority report) needs it. Multi-user concerns go to
  `issues/multi-user-considerations` (root `AGENTS.md`).
- **Company knowledge is prose the agent judges.** A company fact or practice is
  a statement, a prose scope and a dated source, with its revisions kept in the
  same record. The store does not decide relevance through a supplier, VAT or
  usage-share schema; the agent weighs source, date and the company's current
  situation. Writing a fact is an ordinary authorised operation, not a Run.
  Advice from the consult path never becomes a fact on its own; it goes through
  its own review gate. The reasons for a single voucher belong on the voucher.
- **Vouchers, not ledgers of receivables.** Sales and purchases are recorded as
  vouchers. Invoicing, accounts receivable and payable, debt collection and
  payment batches are out of scope: they are integration work against outside
  systems, not an extension of the bookkeeping core.
- **The consult escalation is a later-version concern.** The `consult-llm`
  escalation and its disclosure boundary exist and are tested, but with one
  frontier model interpreting and computing in the same session they add
  little, so they are not to grow onto the default path. The decision was to
  put them behind a default-off setting; that setting is not built, and
  building it waits for a real need.
