# Round 1: `aggountant employee add --interactive`

The dialogue a person meets when they run the agent's ready-made command in
their own terminal. The agent has filled in the id, name and any tax-card
percentage; the person types only the personal identity code and the IBAN.

Open `index.html`. It is one self-contained file with no network use. It starts
in the first prompt, so click the terminal and type. Switch direction with the
picker or, when the terminal does not have focus, keys `1`–`3` and `←`/`→`.
Direction and scenario stay in the URL (`?v=2&s=vanha`), and
`#ah-theme=light|dark` sets the theme.

- **Scenarios** (Tilanne): new person, travel-only payee without a tax card,
  person already in the register, no terminal, `employee show` masked, and
  `employee show --reveal`.
- **Values** (Keksityt arvot): correct, wrong check digit, spaces and lower
  case, a newer century sign, a foreign IBAN. `Liitä` pastes into the terminal,
  `Kopioi` copies so you can paste yourself.
- **Terminal** (Päätteen kyvyt): full, no colour, line by line
  (`TERM=dumb`), and a 40-column window on a wide screen.
- Below the terminal is what the agent sees afterwards. The simulated shell
  also runs `history`, `clear` and `employee list`.

All people and values are invented. Identity codes use the 900–999 range, and
the IBANs use a made-up bank code with valid check digits.

## The directions

| # | Direction | Axis | When it wins | Its cost |
| --- | --- | --- | --- | --- |
| 1 | Hiljainen | No feedback while typing. The verdict appears on the same line after Enter, one field at a time. | The person knows `sudo`-style prompts, or uses a screen reader. The least code and the fewest ways to fail. | You cannot tell whether a paste arrived until you press Enter. A wrong value is retyped whole. For an existing person, both values are asked again. |
| 2 | Muoto | The shape of the value fills in with dots, and errors show before Enter. | The value is pasted, or typed from paper on a phone. Changing only the bank account is one empty Enter and one value. | Raw keyboard mode and redrawing two rows. The length, country code and position of a bad character are visible to someone looking at the screen. |
| 3 | Saattaja | A full-screen guide says why and where, shows only a character count, and judges everything on one review page. | The person does this once a year and wonders whether it is safe. It leaves the least behind in the terminal. | More to read and one more Enter. Errors come only at the end. The largest amount of code and copy. |

For an existing person, 1 asks replace or keep, 2 lets an empty Enter keep a
value, and 3 asks which value to change. None shows the old values, and nothing
is written before every value is valid.

## Terminal capabilities

| | Hiljainen | Muoto | Saattaja |
| --- | --- | --- | --- |
| Needs | Echo off (termios) | Raw mode, cursor up/right, erase below, bracketed paste | Raw mode, alternate screen, cursor positioning, bracketed paste |
| `TERM=dumb` | Unchanged | Asks like Hiljainen | The same steps printed line by line |
| No colour | Unchanged; every verdict is also in words | Same; a bad character is `!` | Same |
| Screen reader | Works as is | Redraws on each key are noisy, so use the line version | Same, use the line version |
| Narrow window | Text wraps | Status is cut to one row; grouping is dropped if an IBAN does not fit | Explanations are dropped first when the window is short |

A program cannot detect a screen reader, so 2 and 3 would need a `--plain` flag
besides `TERM=dumb`.

`--reveal` must erase what it showed. Hiljainen wipes one value at a time,
Muoto hides both after 20 seconds or a key, and Saattaja uses the alternate
screen. It refuses when the terminal cannot erase. The alternate screen is the
safest, because erasing rows can miss some if the window is resized at the wrong
moment. None of them protects against a terminal recorder, or a tmux configured
to keep the alternate screen in its history.

## Recommendation

Build **Muoto**, with **Hiljainen as its line-by-line version**. Hidden input's
main problem is not knowing whether the paste arrived, and Muoto answers it at
once, which matters most in a browser shell on a phone. Take two things from
Saattaja: the alternate screen for `--reveal`, and one sentence on where the
value is stored. The agent's message can carry the rest of the explanation.

## Decisions for the product owner

1. **Direction:** 1, 2, 3 or the combination above.
2. **Is the IBAN needed for a travel-only payee?** In today's code only
   `run-payroll` reads it; `file-wage` does not. The prototype asks for it as
   briefed. I recommend making it optional like the tax card, so that personal
   data nobody uses is not collected.
3. **Language.** Today the CLI's human output is English, and only error `hint`s
   are Finnish. This dialogue is read by a business owner, so the prototype is
   in Finnish. I recommend no stored setting: the agent knows the language of
   the conversation and puts `--lang fi` or `--lang en` in the command.
   Without the flag, follow the locale. JSON keys and error codes stay English.
4. **How much the mask shows.** The prototype shows the last character of the
   identity code, and the first four and last two characters of the IBAN. It
   does not show the individual number, because that reveals sex and the agent
   sees this output too.
5. **`--json` is masked as well.** This changes the present output of
   `employee show`. I recommend it, and that `--reveal` works only in a
   terminal, so that an agent does not get clear text by adding a flag.
6. **The name in the command.** `--name` stays in shell history. The agent
   usually has the name already from the travel claim, so I kept it.
7. **What a replacement keeps.** Today `employee add` rewrites the whole record.
   The prototype keeps the old tax card when the command does not give one.

## Notes for the implementation

- Check that standard input is a terminal; do not fall back to `/dev/tty`. An
  agent's subprocess may have a controlling terminal, and the prompt would then
  appear in the agent's own window. An agent that runs commands in a real
  pseudo-terminal still passes the check, so the skill must also tell it to
  hand the command over.
- Turn echo off before printing the prompt, restore the terminal on every exit
  path, and discard unread input at the end. Otherwise the tail of a paste
  lands in the shell and its history.
- `domain::validate_hetu` puts the raw identity code and the expected check
  character in its error message. Use `model::FinnishPersonId`, whose errors do
  not repeat the value.
- `model::Iban` accepts neither spaces nor lower case, so normalise first. It
  also does not check a country's length. The prototype does, for Finland and
  a few neighbours.
- The refusal without a terminal does not mention JSON on stdin, because an
  agent would read that as advice to ask for the values in chat.
- The proposed flags (`--employee`, `--name`, `--withholding-pct`, `--reveal`)
  and error codes (`INTERACTIVE_NEEDS_TERMINAL`, `REVEAL_NEEDS_TERMINAL`) are
  placeholders. Ctrl-C would exit with 130, keeping the old values with 0.
- A pasted value stays on the clipboard. Only Saattaja says so.

## Checked

Headless Chromium drove every scenario in all three directions, at 1440 and
390 px, with full, colourless and dumb terminals. It used typed keys and real
clipboard pastes, and resized the window mid-dialogue and mid-reveal. After each run it
searched the terminal's scrollback and the agent's view for the typed and stored
values and found none. There were no console messages, network requests or
sideways scrolling. Not tested: a physical phone with its own touch keyboard,
Safari, Firefox, and an actual screen reader.
