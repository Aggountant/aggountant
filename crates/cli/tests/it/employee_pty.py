"""Drive Lomake through a PTY and emulate only the ANSI sequences it emits."""
import codecs
import fcntl
import json
import os
import pathlib
import pty
import re
import select
import signal
import sqlite3
import struct
import subprocess
import sys
import termios
import time

BIN, ROOT = sys.argv[1:]
HETU = "070379-934E"  # fixture uses an individual number in the synthetic 900 range
IBAN = "FI8399999900054320"
UP, DOWN, LEFT, RIGHT = (b"\x1b[A", b"\x1b[B", b"\x1b[D", b"\x1b[C")
ENTER, SHOW, CLEAR, CANCEL = b"\r", b"\x0f", b"\x15", b"\x03"
LABELS = {
    "en": ["Name", "Paid", "Relationship", "Valid from", "Part-owner", "Identity code", "IBAN", "No account", "Withholding", "No tax card", "Confirmed by"],
    "fi": ["Nimi", "Maksetaan", "Suhde yhtiöön", "Voimassa alkaen", "Pääomaosakas", "Henkilötunnus", "Tilinumero", "Tili puuttuu", "Ennakonpidätys", "Kortti puuttuu", "Vahvistaja"],
}


def call(home, *args, data=None, expected=0):
    r = subprocess.run([BIN, "--home", str(home), *args], input=None if data is None else json.dumps(data),
                       text=True, capture_output=True, timeout=10)
    assert r.returncode == expected, (args, r.stdout, r.stderr)
    return json.loads(r.stdout or r.stderr) if "--json" in args or expected else r.stdout


class Screen:
    def __init__(self):
        self.buffer = ""
        self.main = ""
        self.cells = {}
        self.x = self.y = 0
        self.alt = False
        self.enters = self.leaves = self.clears = 0
        self.decoder = codecs.getincrementaldecoder("utf-8")()

    def feed(self, chunk):
        self.buffer += self.decoder.decode(chunk)
        while self.buffer:
            if self.buffer[0] == "\x1b":
                match = re.match(r"\x1b\[([?0-9;]*)([A-Za-z])", self.buffer)
                if match is None:
                    return  # CSI split across reads
                arg, op = match.groups()
                self.buffer = self.buffer[match.end():]
                if arg == "?1049":
                    self.alt = op == "h"
                    self.enters += self.alt
                    self.leaves += not self.alt
                elif op == "J" and arg in ("", "0"):
                    assert self.alt and (self.x, self.y) == (0, 0), "erase outside the alternate screen"
                    self.cells.clear()
                    self.clears += 1
                elif op == "H":
                    self.y, self.x = (int(n) - 1 for n in arg.split(";"))
                else:
                    assert op in "mhl", (arg, op)
                continue
            c, self.buffer = self.buffer[0], self.buffer[1:]
            if self.alt:
                self.cells[self.x, self.y] = c
                self.x += 1
            else:
                self.main += c

    def row(self, y):
        return "".join(self.cells.get((x, y), " ") for x in range(72))

    def focus(self, row):
        return self.cells.get((1, row)) == "▌"

    def layout(self, lang, cols):
        right = min(cols - 1, 72) - 1
        for y, edges in [(0, "╭╮"), (13, "├┤"), (17, "╰╯")]:
            assert self.cells[0, y] + self.cells[right, y] == edges, (lang, cols, y, self.row(y))
        for row, label in enumerate(LABELS[lang], 1):
            assert self.row(row)[4:19].startswith(label), (lang, cols, row, self.row(row))
        for y, x, key in [(18, 1, "↑↓"), (18, 12, "←→"), (18, 23, "Enter"), (19, 1, "Ctrl-O"), (19, 14, "Ctrl-U"), (19, 26, "Ctrl-C")]:
            assert self.row(y)[x:].startswith(key), (lang, cols, y, x, self.row(y))
        assert self.alt and self.enters == 1 and self.leaves == 0


class Terminal:
    def __init__(self, home, cols, *args, term="xterm-256color"):
        self.master, self.slave = pty.openpty()
        self.original = termios.tcgetattr(self.slave)
        self.screen = Screen()
        self.raw = b""
        self.set_size(cols)
        env = dict(os.environ, TERM=term, LC_ALL="C", LANG="C")
        self.proc = subprocess.Popen([BIN, "--home", str(home), *args], stdin=self.slave,
                                     stdout=self.slave, stderr=self.slave, env=env, close_fds=True)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait(timeout=5)
        os.close(self.slave)
        os.close(self.master)

    def set_size(self, cols):
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, cols, 0, 0))

    def until(self, condition, timeout=5):
        limit = time.monotonic() + timeout
        while time.monotonic() < limit:
            if condition(self.screen):
                return
            if select.select([self.master], [], [], 0.05)[0]:
                chunk = os.read(self.master, 65536)
                self.raw += chunk
                self.screen.feed(chunk)
        raise AssertionError(("did not see terminal state", [self.screen.row(y) for y in range(20)], self.screen.main))

    def send(self, keys, condition):
        os.write(self.master, keys)
        self.until(condition)

    def done(self, code, message, timeout=5):
        self.until(lambda s: message in s.main and s.main.endswith("\n"), timeout)
        assert self.proc.wait(timeout=5) == code, self.screen.main
        assert self.screen.enters == self.screen.leaves == 1
        assert len(self.screen.main.splitlines()) == 1, self.screen.main
        assert HETU not in self.screen.main and IBAN not in self.screen.main, self.screen.main
        assert termios.tcgetattr(self.slave) == self.original, "terminal mode not restored"


def paste(text):
    return b"\x1b[200~" + text.encode() + b"\x1b[201~"


def navigate(home, lang, cols):
    identity = "Esimerkki"
    call(home, "init", "--json")
    call(home, "employee", "draft", identity, "--json", data={})
    with Terminal(home, cols, "employee", "edit", identity, "--lang", lang) as t:
        t.until(lambda s: s.focus(1) and "Ctrl-C" in s.row(19))
        s = t.screen
        initial_clears = s.clears
        s.layout(lang, cols)

        def step(keys, focus=None, see=None, row=14):
            t.send(keys, lambda s: (focus is None or s.focus(focus)) and (see is None or see in s.row(row)))
            s.layout(lang, cols)
            assert s.clears == initial_clears, "focus or content cleared the screen"

        def choice(keys, en, fi):
            step(keys, see=fi if lang == "fi" else en)

        def secret_cycle(value, row):
            before = dict(s.cells)
            step(SHOW, see=value, row=row)
            assert all(y == row and x >= 20 for (x, y) in before.keys() | s.cells.keys()
                       if before.get((x, y), " ") != s.cells.get((x, y), " ")), "reveal changed cells outside the value"
            step(SHOW, see="••••", row=row)
            assert value not in s.row(row)

        choice(ENTER, "This is required.", "Tämä tarvitaan.")
        step(paste("Aino Esimerkki"), 1, "Aino Esimerkki", 1)
        step(ENTER, 2)
        choice(RIGHT, "wages", "palkkaa")
        choice(RIGHT, "travel expenses only", "vain matkakorvauksia")
        assert ("Not for travel" if lang == "en" else "Ei palkkaa") in s.row(8)
        choice(LEFT, "wages", "palkkaa")
        step(ENTER, 3)
        first = [("employee", "työntekijä"), ("managing director", "toimitusjohtaja"),
                 ("board member", "hallituksen jäsen"), ("unpaid owner", "palkaton osakas"),
                 ("other fee recipient", "muu palkkion saaja")]
        for en, fi in first:
            choice(RIGHT, en, fi)
        choice(RIGHT, *first[0])
        step(ENTER, 4)
        choice(paste("2026-02-31"), "Enter a date", "Anna päivä")
        step(CLEAR + paste("1.2.2026"), 4, "1.2.2026", 4)
        step(ENTER, 5)
        choice(RIGHT, "no", "ei")
        choice(RIGHT, "yes", "kyllä")
        step(ENTER, 6)
        bad = HETU[:-1] + "Z"
        choice(paste(bad), "Check the identity", "Tarkista henkilötunnus")
        assert bad.encode() not in t.raw
        step(paste(HETU), 6, "✓", 6)
        secret_cycle(HETU, 6)
        step(ENTER, 7)
        step(ENTER, 8)
        choice(RIGHT, "available later", "saan sen myöhemmin")
        choice(RIGHT, "no wages yet", "palkkaa ei makseta vielä")
        step(UP, 7)
        # The checksum is valid but a Finnish IBAN may not have 17 characters.
        choice(paste("FI049999990005432"), "has 18 characters", "on 18 merkkiä")
        step(paste("FI83 9999 9900 0543 20"), 7, "••••••••••••••••••", 7)
        secret_cycle(IBAN, 7)
        step(DOWN, 8, "Account provided" if lang == "en" else "Tili annettu", 8)
        step(DOWN, 9)
        choice(paste("101"), "Enter 0–100", "Anna prosentti")
        step(CLEAR + paste("20,5"), 9, "20,5", 9)
        step(CLEAR + ENTER, 10)
        choice(RIGHT, "available later", "saan sen myöhemmin")
        choice(RIGHT, "no wages yet", "palkkaa ei makseta vielä")
        step(ENTER, 11)
        step(paste("Sini Esimerkki"), 11, "Sini Esimerkki", 11)
        step(ENTER, 12, "Sini Esimerkki")

        # Window resize is the one allowed relayout. Resizing does not enter
        # another buffer or discard input.
        new_cols = 80 if cols == 40 else 40
        t.set_size(new_cols)
        t.proc.send_signal(signal.SIGWINCH)
        t.until(lambda s: s.clears > initial_clears and s.focus(12) and "Ctrl-C" in s.row(19))
        s.layout(lang, new_cols)
        os.write(t.master, ENTER)
        t.done(0, "Tallennettu" if lang == "fi" else "Saved")

    record = call(home, "employee", "show", "--employee", identity, "--json")
    assert record["masked"] and record["iban"] == "FI83…20" and record["hetu"] == "••••••…E", record
    assert record["tax_card"] is None and record["payment"]["why_tax_card"] == "no_wages_yet", record
    assert record["payment"]["why_iban"] is None and "draft" not in record, record
    facts = call(home, "claimant", "history", "--employee", identity, "--json")["facts"]
    assert len(facts) == 2 and all(f["confirmed_by"] == "Sini Esimerkki" for f in facts), facts
    assert all(f["change"]["assert"]["valid_from"] == "2026-02-01" for f in facts), facts
    with Terminal(home, cols, "employee", "edit", identity) as t:
        t.until(lambda s: s.focus(1))
        os.write(t.master, CANCEL)
        t.done(130, "Not saved")
    assert "draft" not in call(home, "employee", "show", identity, "--json"), "an unchanged reason created a draft"


def boundaries(home):
    call(home, "init", "--json")
    for key in ("hetu", "iban"):
        r = call(home, "employee", "draft", "travel", "--json", data={"name": "Aino Esimerkki", key: HETU}, expected=1)
        assert HETU not in str(r), r
    for text in (HETU, HETU[:-1], HETU.replace("-", " "), HETU.replace("-", "–"),
                 "FI83 9999 9900 0543 20", "FI83.9999.9900.0543.20", "fi83_9999_9900_0543_20"):
        assert call(home, "employee", "draft", "travel", "--json", data={"name": text}, expected=1)["error_code"] == "INVALID_EMPLOYEE_DRAFT"
    initial = {"name": "Aino Esimerkki", "paid": "travel_only", "relationship": "board_member",
               "valid_from": "2026-01-01", "part_owner": False, "confirmed_by": "Sini Esimerkki"}
    call(home, "employee", "draft", "travel", "--json", data=initial)
    d = home / "intake/employee-drafts"
    assert (d / ".gitignore").read_text().splitlines()[-1] == "*"
    files = list(d.glob("*.json"))
    assert len(files) == 1
    assert files[0].stat().st_mode & 0o077 == 0
    before = files[0].read_bytes()
    r = call(home / "not-even-a-home", "employee", "edit", "travel", expected=1)
    assert r["error_code"] == "EDIT_NEEDS_TERMINAL", r
    r = call(home / "not-even-a-home", "employee", "show", "travel", "--reveal", "--json", expected=1)
    assert r["error_code"] == "REVEAL_NEEDS_TERMINAL", r
    for args in [("employee", "edit", "travel"), ("employee", "show", "travel", "--reveal")]:
        with Terminal(home / "not-even-a-home", 80, *args, term="dumb") as t:
            t.until(lambda s: "EMPLOYEE_TERMINAL_UNSUPPORTED" in s.main and s.main.endswith("\n"))
            assert t.proc.wait(timeout=5) == 1
            assert t.screen.enters == 0 and termios.tcgetattr(t.slave) == t.original
    with Terminal(home, 80, "employee", "edit", "trave") as t:
        t.until(lambda s: "Unknown id" in s.row(0) and s.focus(3))
        os.write(t.master, ENTER)
        t.done(0, "Not saved")
    for sig in (signal.SIGTERM, signal.SIGUSR1, signal.SIGALRM, signal.SIGABRT):
        with Terminal(home, 80, "employee", "edit", "travel") as t:
            t.until(lambda s: s.focus(6))
            t.send(paste(HETU) + SHOW, lambda s: HETU in s.row(6))
            t.proc.send_signal(sig)
            t.done(128 + sig, "Not saved")
    assert files[0].read_bytes() == before
    with Terminal(home, 80, "employee", "edit", "travel") as t:
        t.until(lambda s: s.focus(6))
        t.send(UP * 5 + CLEAR, lambda s: s.focus(1) and "Aino Esimerkki" not in s.row(1))
        t.send(paste(HETU[:-1]), lambda s: "not a code or account" in s.row(14))
        assert HETU[:-1].encode() not in t.raw
        os.write(t.master, CANCEL)
        t.done(130, "Not saved")
    assert files[0].read_bytes() == before, "cancel discarded the prepared name"
    with Terminal(home, 40, "employee", "edit") as t:
        t.until(lambda s: "travel" in s.row(2))
        t.send(ENTER, lambda s: s.focus(6))
        t.send(paste(HETU) + UP * 5, lambda s: s.focus(1))
        t.send(CLEAR + paste("Olli Esimerkki"), lambda s: "Olli Esimerkki" in s.row(1))
        os.write(t.master, CANCEL + b"unread input\r")
        t.done(130, "Not saved")
        assert not select.select([t.slave], [], [], 0)[0], "input left pending after cancel"
    draft = call(home, "employee", "show", "travel", "--json")["draft"]
    assert draft["name"] == "Olli Esimerkki" and draft["missing"] == ["hetu"], draft
    assert HETU.encode() not in files[0].read_bytes()
    with Terminal(home, 80, "employee", "edit", "travel") as t:
        t.until(lambda s: s.focus(6))
        t.send(paste(HETU) + ENTER, lambda s: s.focus(12))
        os.write(t.master, ENTER)
        t.done(0, "Saved")
    value = call(home, "employee", "show", "travel", "--json")
    assert value["iban"] is None and value["tax_card"] is None and value["payment"]["kind"] == "travel_only", value
    with Terminal(home, 80, "employee", "show", "travel", "--reveal") as t:
        t.until(lambda s: HETU in s.row(3))
        os.write(t.master, ENTER)
        t.done(0, "Values are hidden")
    with Terminal(home, 80, "employee", "show", "travel", "--reveal") as t:
        t.until(lambda s: HETU in s.row(3))
        started = time.monotonic()
        t.done(0, "Values are hidden", timeout=25)
        assert time.monotonic() - started >= 19
        assert HETU not in t.screen.row(3)
    change = call(home, "employee", "draft", "travel", "--json", data={"relationship": "employee"}, expected=1)
    assert change["error_code"] == "EMPLOYEE_CLAIMANT_ALREADY_RECORDED"
    assert "draft" not in call(home, "employee", "show", "travel", "--json")
    # Simulate a draft that predates the confirmed register facts.
    files[0].write_bytes(before)
    with Terminal(home, 80, "employee", "edit", "travel") as t:
        t.done(1, "EMPLOYEE_CLAIMANT_ALREADY_RECORDED")
    assert files[0].read_bytes() == before
    call(home, "employee", "draft", "travel", "--discard", "--json")
    call(home, "employee", "draft", "travel", "--json", data={"ask": ["iban"]})
    with Terminal(home, 80, "employee", "edit", "travel") as t:
        t.until(lambda s: s.focus(7))
        t.send(paste("FI8399"), lambda s: "••••" in s.row(7))
        os.write(t.master, CANCEL)
        t.done(130, "Not saved")
    assert call(home, "employee", "draft", "travel", "--discard", "--json")["discarded"]
    call(home, "employee", "add", "--json", data={"employee_id": "legacy", "name": "Aino Esimerkki",
         "hetu": HETU, "iban": IBAN, "tax_card": {"withholding_pct": IBAN}})
    legacy = call(home, "employee", "show", "legacy", "--json")
    assert legacy["tax_card"] is None and legacy["tax_card_invalid"], legacy
    assert IBAN not in str(legacy) and HETU not in str(legacy), legacy


def legacy_ids(home):
    call(home, "init", "--json")
    visible = ("emp-20260101-001", "person@example:1", "emp-" + "x" * 140)
    hidden = (HETU, IBAN, "Legacy account GB81 TESX 9999 9900 0543 20",
              "Legacy id " + HETU.replace("-", " "), "fi83_9999_9900_0543_20")
    missing = "emp-20260101-002"
    record = {"name": "Aino Esimerkki", "hetu": HETU, "iban": IBAN,
              "tax_card": {"withholding_pct": "20.00"}}
    for new_id in (missing, hidden[-1]):
        assert call(home, "employee", "add", "--json", expected=1,
                    data=dict(record, employee_id=new_id))["error_code"] == "INVALID_EMPLOYEE_ID"
    # Seed old-format rows, bypassing the current new-id guard but still
    # exercising the real CLI and ledger for every subsequent operation.
    with sqlite3.connect(home / "masterdata/pii.sqlite") as db:
        db.executemany("INSERT INTO employee(employee_id, sealed) VALUES(?, ?)",
                       [(id, json.dumps(dict(record, employee_id=id)).encode()) for id in visible + hidden])
    db.close()
    listed = call(home, "employee", "list", "--json")
    assert sorted(listed["employees"]) == sorted(visible + ("[redacted]",) * len(hidden)), listed
    for id in visible + hidden:
        shown_id = id if id in visible else "[redacted]"
        assert call(home, "employee", "add", "--json", data=dict(record, employee_id=id))["employee_id"] == shown_id
        staged = call(home, "employee", "draft", id, "--json", data={
            "name": "Olli Esimerkki", "paid": "wage", "relationship": "employee",
            "valid_from": "2026-01-01", "part_owner": False, "confirmed_by": "Sini Esimerkki"})
        assert staged["employee_id"] == shown_id and not staged["draft"]["missing"], staged
        if id in hidden:
            assert staged["draft"]["next_command"] == "aggountant employee edit", staged
            assert id not in json.dumps(staged)
        listed = call(home, "employee", "list", "--json")
        assert listed["drafts"] == [shown_id], listed
        with Terminal(home, 80, "employee", "edit", "--", id) as t:
            t.until(lambda s: s.focus(1) and "Olli Esimerkki" in s.row(1))
            t.send(ENTER, lambda s: s.focus(12))
            os.write(t.master, ENTER)
            t.done(0, "Saved")
        updated = call(home, "employee", "show", "--json", "--", id)
        assert updated["employee_id"] == shown_id and updated["name"] == "Olli Esimerkki", updated
        assert HETU not in str(updated) and IBAN not in str(updated) and "draft" not in updated
        if id in hidden:
            assert id not in json.dumps(updated)
    with Terminal(home, 80, "employee", "edit") as t:
        t.until(lambda s: HETU in s.row(2) and IBAN in s.row(3))
        t.send(ENTER, lambda s: s.focus(1) and "Olli Esimerkki" in s.row(1))
        os.write(t.master, CANCEL)
        t.done(130, "Not saved")
    intent = {"payment_date": "2026-02-27", "employees": [
        {"employee_id": id, "gross": {"amount": "3000.00", "currency": "EUR"}, "tulolaji": "201"}
        for id in visible + hidden]}
    # The retired run computes no wages; its refusal must not repeat an id either.
    refused = call(home, "run-payroll", "start", "--json", data=intent, expected=1)
    assert refused["error_code"] == "PAYROLL_RATES", refused
    assert not any(id in json.dumps(refused) for id in hidden), refused


def closed_terminal(home):
    """Closing the window ends every screen; none may stay running on a dead terminal."""
    call(home, "init", "--json")
    call(home, "employee", "add", "--json", data={"employee_id": "olli", "name": "Olli Esimerkki",
         "hetu": HETU, "iban": IBAN, "tax_card": None})
    for args in (("edit", "olli"), ("edit",), ("show", "olli", "--reveal")):
        # SIGHUP does not reach a process that ignores it or has another
        # controlling terminal, so the closed terminal must be enough.
        master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
        proc = subprocess.Popen([BIN, "--home", str(home), "employee", *args], stdin=slave, stdout=slave, stderr=slave,
                                env=dict(os.environ, TERM="xterm-256color"), close_fds=True, start_new_session=True)
        try:
            os.close(slave)
            seen = b""
            while not any(text in seen for text in (b"Olli", b"olli", IBAN.encode())):
                assert select.select([master], [], [], 5)[0], (args, seen)
                seen += os.read(master, 65536)
            time.sleep(0.3)  # let it wait for a key
            assert proc.poll() is None, (args, proc.returncode)
            os.close(master)
            assert proc.wait(timeout=5) != 0, args
        finally:
            proc.kill()
            proc.wait()


for lang in ("fi", "en"):
    for cols in (80, 40):
        navigate(pathlib.Path(ROOT) / f"{lang}-{cols}", lang, cols)
boundaries(pathlib.Path(ROOT) / "boundaries")
legacy_ids(pathlib.Path(ROOT) / "legacy-ids")
closed_terminal(pathlib.Path(ROOT) / "closed-terminal")
