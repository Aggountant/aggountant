# Round 2: `aggountant employee edit <id>`

A riff on round 1's Muoto. The agent saves what it knows as a draft and hands
over a command that carries only an id. The person completes and corrects the
record in their own terminal, and it goes into the register when they save.

Open `index.html`: one self-contained file, no network. Click the terminal and
type. The picker or keys `1`–`3` switch direction when the terminal does not
have focus. The URL keeps the choice (`?v=2&s=vaihto`), and
`#ah-theme=light|dark` sets the page theme. The Pääte controls change the
terminal itself: 24-bit colour, 16 colours or none, dark or light background,
40 columns, and line by line.

The three amounts of work are the scenarios **Kaksi puuttuu**, **Melkein tyhjä
luonnos** and **Tili vaihtuu**. The others are an unknown id, no id, the agent
running the command itself, and `employee show` masked and with `--reveal`. All
people and values are invented; identity codes use the 900–999 range.

## The directions

All three use the same input: dots fill the value's shape, errors show before
Enter, and `Ctrl-O` shows or hides the value.

| # | Direction | Axis | When it wins | Its cost |
| --- | --- | --- | --- | --- |
| 1 | Askeleet | One question at a time on the ordinary screen. Each answer folds into one line, and those lines stay in the terminal. | The first time, and an almost empty draft. Nothing to learn: read, answer, Enter. | Correcting another field takes a detour through a list. The masked summary and the name stay in scrollback. |
| 2 | Lomake | One card with every field open. Arrows move, typing edits at once, Enter jumps to the next missing field. | All three amounts of work look the same. Best when most is ready and one thing changes. | Needs about 18 rows; in a shorter window blank rows and explanations go first. Choices show one option at a time. |
| 3 | Työpöytä | Full screen: grouped list on the left, the open field with its reason on the right. Esc cancels one field. | The person wants to know why something is asked, or edits often. | Two modes, list and field, must be understood. It is heavy for two values, and a narrow window becomes two pages. |

Visual choices were checked against the sources of clack (rail, `◆` and `◇`
states) and huh (thick bar on the active field, separate light and dark
colours). The rest is common practice in tools like lazygit and fzf: titles in
borders and a key line that lists only keys that work now. Nothing is animated.
Every state has a sign or a word besides colour.

## The show/hide key: `Ctrl-O`

It starts hidden in every field and hides again when you leave the field. The
key is listed on screen once there is something to show. The touch row has it as
**Näytä**.

| Key | Verdict |
| --- | --- |
| `Ctrl-O` | Chosen. A raw terminal and tmux 3.4 with default settings passed it through, and xterm.js in Chromium delivered it and stopped the browser's own action. It is not in VS Code's list of commands that bypass the terminal. tmux uses it only after its prefix. On macOS, `Ctrl-O` is special only when the terminal is not in raw mode. |
| `Ctrl-R`, `Ctrl-Y`, `Ctrl-G` | Also got through. `Ctrl-R` means history search to shell users and reload in a browser, so a lost focus would reload the page. The others have no advantage. |
| `Ctrl-E` | Rejected: end of line, and quick open in VS Code. |
| `Ctrl-V` | Rejected: paste. xterm.js sent the key as well as leaving paste to the browser, so one press would do both. |
| `Ctrl-S` | Rejected: freezes output in many terminals outside raw mode. |
| `Ctrl-T`, `Ctrl-N`, `Ctrl-W` | Rejected: browsers use these for tabs and windows. |
| `F2`, `Alt` keys | Rejected: missing from touch keyboards, and on a Mac they need `Fn` or a setting. |
| `Tab`, `Esc` | Needed for moving and cancelling. |
| Space or a symbol | Space is typed when copying a grouped IBAN. A symbol such as `*` would work without a Ctrl key, but a slip would reveal the value. It is the fallback if some browser shell has no Ctrl key. |
| Hold to show | Not possible: ordinary terminals do not report a key being released. |

**Shared screen.** The value turns amber, and the frame says `näkyvissä 20 s`.
It hides after 20 seconds without a key press. The program cannot know that a
screen is shared, so it never shows a value by itself, and it does not show the
register's old value here at all.

**Scrollback.** A visible value is drawn only on the terminal's alternate
screen, at the same height, so it never reaches the main screen or its
history, even if the program is killed or the window is resized. A terminal
without an alternate screen gets the line version, which cannot show values. A
session recorder, or a tmux set to keep the alternate screen, still sees it.

## The verb and the draft

**`edit`** describes all three uses: completing a draft, changing a registered
person, and starting from nothing. `add` is wrong for a person who exists,
and `complete` is wrong for one who does not need completing.

- Unknown id: the dialogue names the closest known id and offers to open it,
  start a new person or stop. A typo therefore does not create a person.
- No id: a list of drafts and registered people, plus a new person.
- The short command needs to find the company's books. The CLI already does
  this from `$AGGOUNTANT_HOME`, its config file or the nearest `.aggountant`
  marker, so the agent asks the person to open the terminal in that folder.

**Creating it.** The agent runs `aggountant employee draft <id>` with JSON on
stdin. The answer lists what is missing and the command to hand over. A draft
that contains an identity code or an IBAN is refused. For a registered person,
`{"ask":["iban"]}` opens the dialogue at that field.

**Where it is.** In a new table in `masterdata/pii.sqlite`. A separate draft
file would be unsafe: a home's `.gitignore` covers only that store, and
aggountant never rewrites an existing `.gitignore`.

**When it disappears.** When the person saves, in the same transaction, or when
someone discards it (`employee draft <id> --discard`, not in the prototype). It
does not expire silently; `employee list` shows it.

**Ctrl-C.** Nothing goes into the register. Visible corrections stay in the
draft, but hidden values do not and must be typed again. So a draft never
contains anything the agent must not see. If the process is killed, the draft
is as it was when the dialogue opened.

**What the agent reads.** `employee show <id>` gives the draft with what is
missing, or the record with the identity code and IBAN masked. `--reveal`
refuses with `--json`, through a pipe and without a terminal.

## Fields

| Field | Source |
| --- | --- |
| Name, identity code, IBAN, withholding percentage | `EmployeeState` today |
| Relationship and its start date, part-owner | The claimant register (`domain::workplace`), ADR-11 section 1 |
| Paid wages, or travel expenses only | **New.** Decides whether the IBAN and tax card are needed. |
| Why the IBAN or tax card is missing | **New.** Asked only when wages are paid: "later" or "no wages yet". |

No choice is preselected, because the claimant register's facts must be
confirmed by a person, not accepted with a stray Enter. The regular workplace is
left out: it needs a place, a role and a legal basis, and it matters only for
trips. The agent already records it with `claimant`.

## New compared with the issue

The issue asks for `employee add --interactive` with two hidden prompts, a
masked `employee show`, and an optional tax card. This round adds the `edit`
verb, the stored draft and its command, editing of every field, show and hide,
the claimant facts in the same dialogue, an optional IBAN, and the two new
fields above. The issue's text and acceptance criteria need updating after the
choice.

## What would carry it in Rust

Recommendation: **crossterm** for keys, paste, raw mode, resize and the
alternate screen, and our own drawing, about the size of the prototype's
`Painter`. Versions and dates are from crates.io on 22.12.2026.

| Crate | Licence | Latest | Verdict |
| --- | --- | --- | --- |
| crossterm | MIT | 0.29.0, 5.4.2025; commits in its repository this week | Has bracketed paste and key parsing. The long gap between releases is its weak point. New to the dependency tree, along with mio and signal-hook. |
| rustix | Apache-2.0 or MIT | 1.1.7, 22.12.2026 | Already in `Cargo.lock`. Has raw mode, window size and input flush, but we would write key and paste parsing ourselves. The alternative if we want no new dependency. |
| ratatui | MIT | 0.30.2, 19.6.2026 | Good for Työpöytä, more than Lomake needs. |
| cliclack | MIT | 0.5.8, 9.12.2026 | Looks like Askeleet, but its password field shows only a mask: no shape, no show key. |
| inquire, dialoguer | MIT | 0.9.5, 15.11.2026; 0.12.1, 7.12.2026 | One prompt at a time; they do not fit a card. Not examined at source level. |
| rpassword | Apache-2.0 | 7.5.5, 10.11.2026 | Hidden line input only. |

All these licences are on the list in `deny.toml`. Two things to know:

- When stdin is not a terminal, crossterm opens `/dev/tty`. We must check
  stdin first and refuse, or the dialogue could appear in the agent's terminal.
- Its input buffers are not wiped, so a typed value can stay in the process's
  memory until it exits.

## Decisions for the product owner

1. **Direction:** Askeleet, Lomake or Työpöytä.
2. **The id.** `maija-meikalainen` is itself a name, and it stays in shell
   history. A neutral id such as `tyontekija-1` leaks nothing but is harder to
   recognise. I recommend the readable id for a small company, with the agent
   telling the person that it is visible.
3. **Are the claimant facts saved here?** They are dated and never edited, so
   changing a relationship means a new entry or a correction with a reason. I
   recommend that this dialogue records the first ones, and that later changes
   to them go through `claimant` until that is designed.
4. **Who confirmed the facts?** The register requires a name. I recommend that
   the draft names the user, and the save screen shows it. The prototype does
   not show this yet.
5. **One relationship or several.** The register allows several at once; the
   prototype asks for one, and the agent can add others.
6. **Hidden values after Ctrl-C** are typed again. Keeping them would be more
   convenient, but then the draft would contain personal data.
7. **Language** is still open from round 1. This dialogue is in Finnish.

## Recommendation

**Lomake.** It opens the same way whether two values are missing, most are, or
one changes, and Enter still leads through the missing ones like Askeleet does.
Everything can be seen and corrected without a detour, and nothing but the
result stays in the terminal. The line version of all three is the same, so it
is built once.

## Checked

Headless Chromium drove every scenario in every direction at 1440 and 390 px,
in full colour, 16 colours and no colour, on dark and light backgrounds, at 40
columns and line by line. It typed and pasted values, showed and hid them,
resized the window while a value was visible, and waited out the 20 seconds.
Throughout, it searched the terminal's main screen and the agent's view for the
values and found none. There were no console messages, network requests or
sideways scrolling. The keys were also tried in real tmux 3.4 and xterm.js 6.0.
Not tested: a physical phone, Safari, Firefox, macOS terminals, VS Code itself,
or a screen reader.
