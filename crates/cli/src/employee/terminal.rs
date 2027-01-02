//! Terminal ownership and events. All visible secrets are confined to this
//! guard's alternate screen, including during selection, resize and unwind.
use std::{
    io::{self, Stdout},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use aggountant_ledger::EmployeeState;
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    execute,
    style::{Attribute, SetAttribute},
    terminal::{Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use rustix::{
    event::{poll, PollFd, PollFlags, Timespec},
    stdio,
    termios::{self, OptionalActions, Termios},
};
use signal_hook::{
    consts::signal::{
        SIGABRT, SIGALRM, SIGHUP, SIGINT, SIGPROF, SIGQUIT, SIGTERM, SIGTSTP, SIGUSR1, SIGUSR2,
        SIGVTALRM, SIGXCPU, SIGXFSZ,
    },
    low_level, SigId,
};

use super::{
    draft::validate_id,
    form::{Field, Form, FIELDS},
    io_error, CliError, Language,
};

mod draw;
use draw::{Frame, Layout, Painter, Style};

const REVEAL_FOR: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(80);

pub(super) struct Terminal {
    out: Stdout,
    original: Termios,
    signalled: Arc<AtomicUsize>,
    hooks: Vec<SigId>,
    alternate: bool,
    raw: bool,
}

impl Terminal {
    pub(super) fn open() -> io::Result<Self> {
        let stdin = stdio::stdin();
        let mut term = Self {
            out: io::stdout(),
            original: termios::tcgetattr(stdin)?,
            signalled: Arc::new(AtomicUsize::new(0)),
            hooks: Vec::new(),
            alternate: false,
            raw: false,
        };
        // Catch before raw mode and keep the handlers until after cleanup.
        // Externally delivered signals can request an orderly exit. This is
        // not recovery from abort(), synchronous faults, SIGSTOP or SIGKILL.
        for sig in [
            SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGTSTP, SIGUSR1, SIGUSR2, SIGALRM, SIGVTALRM,
            SIGPROF, SIGXCPU, SIGXFSZ, SIGABRT,
        ] {
            term.hooks.push(signal_hook::flag::register_usize(
                sig,
                term.signalled.clone(),
                sig as usize,
            )?);
        }
        let mut raw = term.original.clone();
        raw.make_raw();
        termios::tcsetattr(stdin, OptionalActions::Flush, &raw)?;
        term.raw = true;
        term.alternate = true;
        execute!(
            term.out,
            EnterAlternateScreen,
            MoveTo(0, 0),
            Clear(ClearType::FromCursorDown),
            Hide,
            EnableBracketedPaste
        )?;
        Ok(term)
    }

    pub(super) fn signal(&self) -> Option<u8> {
        let n = self.signalled.load(Ordering::Relaxed) as u8;
        (n != 0).then_some(n)
    }

    fn event(&self) -> io::Result<Input> {
        if let Some(sig) = self.signal() {
            return Ok(Input::Signal(sig));
        }
        // Crossterm never returns from a read of a closed terminal: it retries
        // end-of-file forever, and the signal flag above is not checked again.
        // So wait here and let it read only while the terminal is open. Its
        // own queue comes first, or each queued key would wait out POLL.
        if hung_up(Duration::ZERO)? {
            return Ok(Input::Signal(SIGHUP as u8));
        }
        if !event::poll(Duration::ZERO)? {
            return Ok(if hung_up(POLL)? {
                Input::Signal(SIGHUP as u8)
            } else {
                Input::Idle
            });
        }
        if let Some(sig) = self.signal() {
            return Ok(Input::Signal(sig));
        }
        match event::read()? {
            Event::Resize(..) => Ok(Input::Resize),
            Event::Paste(text) => Ok(Input::Paste(text)),
            Event::Key(k) if k.kind != KeyEventKind::Release => Ok(Input::Key(k)),
            _ => Ok(Input::Idle),
        }
    }
    pub(super) fn restore(&mut self) -> io::Result<()> {
        let screen = if std::mem::take(&mut self.alternate) {
            // Erase without the full-screen clear that can move old contents
            // into terminal history. Keep echo off until input is flushed.
            execute!(
                self.out,
                DisableBracketedPaste,
                SetAttribute(Attribute::Reset),
                MoveTo(0, 0),
                Clear(ClearType::FromCursorDown),
                LeaveAlternateScreen,
                Show
            )
        } else {
            Ok(())
        };
        if self.raw {
            loop {
                match termios::tcsetattr(stdio::stdin(), OptionalActions::Flush, &self.original) {
                    Err(rustix::io::Errno::INTR) => continue,
                    result => result?,
                }
                break;
            }
            self.raw = false;
        }
        screen
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.restore();
        for hook in self.hooks.drain(..) {
            low_level::unregister(hook);
        }
    }
}

/// Wait up to `timeout` for input; true once the terminal is gone.
fn hung_up(timeout: Duration) -> io::Result<bool> {
    let stdin = stdio::stdin();
    let mut fds = [PollFd::new(&stdin, PollFlags::IN)];
    let timeout = Timespec::try_from(timeout).expect("poll timeout fits");
    match poll(&mut fds, Some(&timeout)) {
        Err(rustix::io::Errno::INTR) => Ok(false), // resize or a caught signal
        Err(error) => Err(error.into()),
        Ok(_) => Ok(fds[0]
            .revents()
            .intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)),
    }
}

fn size() -> io::Result<(u16, u16)> {
    let ws = termios::tcgetwinsize(stdio::stdout())?;
    Ok((ws.ws_col, ws.ws_row))
}

enum Input {
    Idle,
    Signal(u8),
    Resize,
    Paste(String),
    Key(KeyEvent),
}

pub(super) enum Completion {
    Save(Box<Form>),
    Cancel {
        form: Option<Box<Form>>,
        signal: Option<u8>,
    },
}

fn cancel(signal: Option<u8>) -> Completion {
    Completion::Cancel { form: None, signal }
}

fn ctrl(k: KeyEvent, c: char) -> bool {
    k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char(c)
}

pub(super) fn edit(
    term: &mut Terminal,
    id: Option<&str>,
    ids: &[String],
    lang: Language,
    load: impl FnOnce(&str) -> Result<Form, CliError>,
) -> Result<Completion, CliError> {
    if let Some(sig) = term.signal() {
        return Ok(cancel(Some(sig)));
    }
    let mut painter = Painter::new(size().map_err(io_error)?);
    let selected = match id {
        Some(id) if ids.iter().any(|known| known == id) => Selected::Id(id.into()),
        _ => select_person(term, &mut painter, id, ids, lang).map_err(io_error)?,
    };
    let id = match selected {
        Selected::Id(id) => id,
        Selected::Cancel(signal) => return Ok(cancel(signal)),
    };
    let form = load(&id)?;
    form_loop(term, &mut painter, form, lang).map_err(io_error)
}

fn form_loop(
    term: &mut Terminal,
    painter: &mut Painter,
    mut form: Form,
    l: Language,
) -> io::Result<Completion> {
    let mut focus = form.next().unwrap_or(Field::Name);
    let mut pos = form.value(focus).chars().count();
    let mut reveal_until = None;
    let mut message = None;
    let mut layout = Layout::new(painter.size());
    let mut redraw = true;
    loop {
        if redraw {
            let frame = form_frame(
                &form,
                focus,
                pos,
                reveal_until.is_some(),
                message,
                layout,
                l,
            );
            painter.draw(&mut term.out, frame)?;
        }
        let input = term.event()?;
        let expired = reveal_until.is_some_and(|until| Instant::now() >= until);
        if expired {
            reveal_until = None;
        }
        redraw = expired || !matches!(input, Input::Idle);
        match input {
            Input::Idle => continue,
            Input::Resize => {
                painter.resize(&mut term.out, size()?)?;
                layout = Layout::new(painter.size());
                reveal_until = None;
            }
            Input::Signal(sig) => return Ok(cancel(Some(sig))),
            Input::Key(k) if ctrl(k, 'c') || ctrl(k, 'z') || k.code == KeyCode::Esc => {
                let signal = if ctrl(k, 'c') {
                    Some(SIGINT as u8)
                } else if ctrl(k, 'z') {
                    Some(SIGTSTP as u8)
                } else {
                    None
                };
                return Ok(Completion::Cancel {
                    form: Some(Box::new(form)),
                    signal,
                });
            }
            _ if layout.is_none() => continue, // no hidden input into an undrawable form
            Input::Key(k) => {
                if ctrl(k, 'o') {
                    if focus.secret() && !form.value(focus).is_empty() {
                        reveal_until = if reveal_until.is_some() {
                            None
                        } else {
                            Some(Instant::now() + REVEAL_FOR)
                        };
                    }
                    continue;
                }
                message = None;
                let old = focus;
                if reveal_until.is_some() {
                    reveal_until = Some(Instant::now() + REVEAL_FOR);
                }
                match k.code {
                    KeyCode::Up | KeyCode::BackTab => focus = adjacent(focus, -1),
                    KeyCode::Down | KeyCode::Tab => focus = adjacent(focus, 1),
                    KeyCode::Enter if focus == Field::Save => {
                        if let Some(missing) = form.missing().into_iter().next() {
                            focus = missing;
                            message = Some(l.text(
                                "Täydennä tämä ennen tallennusta.",
                                "Complete this before saving.",
                            ));
                        } else {
                            return Ok(Completion::Save(Box::new(form)));
                        }
                    }
                    KeyCode::Enter => match form.accept(focus, l) {
                        Ok(()) => focus = form.next().unwrap_or(Field::Save),
                        Err(error) => message = Some(error),
                    },
                    _ if form.inactive(focus, l).is_some() || focus == Field::Save => {}
                    _ if !focus.choices().is_empty() => match k.code {
                        KeyCode::Left => form.select(focus, -1),
                        KeyCode::Right | KeyCode::Char(' ') => form.select(focus, 1),
                        KeyCode::Char(c) if c.is_ascii_digit() => {
                            if let Some((tag, _, _)) = c
                                .to_digit(10)
                                .and_then(|i| i.checked_sub(1))
                                .and_then(|i| focus.choices().get(i as usize))
                            {
                                form.set(focus, (*tag).into());
                            }
                        }
                        _ => {}
                    },
                    _ if focus == Field::Iban
                        && k.code == KeyCode::Delete
                        && form.value(focus).is_empty() =>
                    {
                        form.remove_old_iban()
                    }
                    _ => {
                        let (value, next_pos) = edit_key(form.value(focus), pos, k, focus.secret());
                        if let Some(value) = value {
                            form.set(focus, value);
                        }
                        pos = next_pos;
                    }
                }
                if focus != old {
                    pos = form.value(focus).chars().count();
                    reveal_until = None;
                }
                if form.value(focus).is_empty() {
                    reveal_until = None;
                }
            }
            Input::Paste(paste) => {
                if focus == Field::Save
                    || !focus.choices().is_empty()
                    || form.inactive(focus, l).is_some()
                {
                    continue;
                }
                if let Some((value, next_pos)) = insert(
                    form.value(focus),
                    pos,
                    &paste,
                    focus.secret(),
                    focus.secret(),
                ) {
                    form.set(focus, value);
                    pos = next_pos;
                    message = None;
                } else {
                    message = Some(l.text("Liitä yksi lyhyt arvo.", "Paste one short value."));
                }
                // A paste may contain a new secret even if the previous one was visible.
                reveal_until = None;
            }
        }
    }
}

fn adjacent(field: Field, dir: isize) -> Field {
    FIELDS[(field as isize + dir).rem_euclid(FIELDS.len() as isize) as usize]
}

fn byte_at(v: &str, pos: usize) -> usize {
    v.char_indices().nth(pos).map_or(v.len(), |(i, _)| i)
}

fn insert(
    v: &str,
    pos: usize,
    pasted: &str,
    secret: bool,
    replace: bool,
) -> Option<(String, usize)> {
    let value = if secret {
        pasted
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_uppercase()
    } else {
        pasted.to_owned()
    };
    if value.chars().any(|c| c.is_control()) {
        return None;
    }
    let (v, pos) = if replace { ("", 0) } else { (v, pos) };
    let added = value.chars().count();
    if v.chars().count() + added > 60 {
        return None;
    }
    let (a, b) = v.split_at(byte_at(v, pos));
    Some((format!("{a}{value}{b}"), pos + added))
}

fn edit_key(v: &str, pos: usize, k: KeyEvent, secret: bool) -> (Option<String>, usize) {
    let len = v.chars().count();
    let remove = |start, stop| format!("{}{}", &v[..byte_at(v, start)], &v[byte_at(v, stop)..]);
    match k.code {
        KeyCode::Left => (None, pos.saturating_sub(1)),
        KeyCode::Right => (None, (pos + 1).min(len)),
        KeyCode::Home => (None, 0),
        KeyCode::End => (None, len),
        KeyCode::Backspace if pos > 0 => (Some(remove(pos - 1, pos)), pos - 1),
        KeyCode::Delete if pos < len => (Some(remove(pos, pos + 1)), pos),
        _ if ctrl(k, 'u') => (Some(String::new()), 0),
        KeyCode::Char(c)
            if !k
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            insert(v, pos, c.encode_utf8(&mut [0; 4]), secret, false)
                .map_or((None, pos), |(v, p)| (Some(v), p))
        }
        _ => (None, pos),
    }
}

fn form_frame(
    form: &Form,
    focus: Field,
    pos: usize,
    reveal: bool,
    message: Option<&str>,
    layout: Option<Layout>,
    l: Language,
) -> Frame {
    let Some(layout) = layout else {
        return Frame::too_small(l);
    };
    let mut f = layout.frame(Some(form.title()), Some(form.origin(l)));
    let mut cursor = None;
    for (i, field) in FIELDS.into_iter().enumerate() {
        let y = i + 1;
        let active = field == focus;
        let inactive = form.inactive(field, l).is_some();
        let style = if inactive {
            Style::Dim
        } else if active {
            Style::Bold
        } else {
            Style::Normal
        };
        if active {
            f.put(1, y, "▌", 1, Style::Bold);
        }
        if field == Field::Save {
            f.put(3, y, field.label(l), layout.width() - 4, style);
            continue;
        }
        let status = if inactive {
            "·"
        } else if form.error(field, l).is_some() {
            "×"
        } else if !form.has(field) {
            "○"
        } else {
            "✓"
        };
        f.put(2, y, status, 1, style);
        f.put(4, y, field.label(l), 15, style);
        let value_x = 20;
        let value_w = layout.width() - value_x - 1;
        let value = form.display(field, l, active, active && reveal);
        if active && !inactive && field.choices().is_empty() {
            let (value, column) = draw::viewport(&value, pos, value_w);
            f.put(
                value_x,
                y,
                value,
                value_w,
                if reveal && field.secret() {
                    Style::Reveal
                } else {
                    style
                },
            );
            cursor = Some((value_x + column, y));
        } else {
            f.put(value_x, y, &value, value_w, style);
        }
    }
    let panel_y = FIELDS.len() + 2;
    if focus == Field::Save {
        if let Some(name) = form.confirmer() {
            let label = l.text("Vahvistaja: ", "Confirmed by: ");
            f.wrap(
                2,
                panel_y,
                &format!("{label}{name}"),
                layout.width() - 4,
                2,
                Style::Bold,
            );
        } else {
            f.put(
                2,
                panel_y,
                l.text(
                    "Suhde- ja osakastiedot ennallaan.",
                    "Claimant facts unchanged.",
                ),
                layout.width() - 4,
                Style::Dim,
            );
        }
        f.put(
            2,
            panel_y + 2,
            focus.explanation(l),
            layout.width() - 4,
            Style::Normal,
        );
    } else {
        let selected = form.display(focus, l, false, false);
        let status = message
            .or_else(|| form.status(focus, l))
            .or_else(|| (!focus.choices().is_empty()).then_some(selected.as_str()));
        f.put(
            2,
            panel_y,
            status.unwrap_or(""),
            layout.width() - 4,
            if message.is_some() || form.error(focus, l).is_some() {
                Style::Bold
            } else {
                Style::Normal
            },
        );
        let why = if focus == Field::Iban && form.value(Field::Iban).is_empty() {
            l.text(
                "Kirjoita tai liitä. Del poistaa vanhan tilin.",
                "Type or paste. Del removes the old account.",
            )
        } else {
            focus.explanation(l)
        };
        f.wrap(2, panel_y + 1, why, layout.width() - 4, 2, Style::Dim);
    }
    layout.keys(&mut f, l, focus, !form.value(focus).is_empty());
    f.cursor = cursor;
    f
}

enum Selected {
    Id(String),
    Cancel(Option<u8>),
}

fn select_person(
    term: &mut Terminal,
    painter: &mut Painter,
    id: Option<&str>,
    ids: &[String],
    l: Language,
) -> io::Result<Selected> {
    let mut entries: Vec<(&str, String)> = if id.is_some() {
        Vec::new()
    } else {
        ids.iter()
            .map(|id| {
                // The picker is on the alternate screen: this is where a
                // person can identify a legacy id that list cannot print.
                let mut label = String::new();
                for c in id.chars() {
                    if aggountant_model::unsafe_display_char(c) {
                        label.extend(c.escape_unicode());
                    } else {
                        label.push(c);
                    }
                }
                (id.as_str(), label)
            })
            .collect()
    };
    let new = entries.len();
    let new_label = id.map_or_else(
        || l.text("Uusi henkilö", "New person").into(),
        |id| format!("{} {id}", l.text("Luo", "Create")),
    );
    entries.push(("", new_label));
    entries.push(("", l.text("Lopeta", "Stop").into()));
    // A typo is not confirmation to edit a different person or create one.
    let mut at = if id.is_some() { entries.len() - 1 } else { 0 };
    loop {
        let (w, h) = painter.size();
        let mut f = Frame::new(w, h);
        f.put(
            1,
            0,
            if id.is_some() {
                l.text("Tuntematon tunniste", "Unknown id")
            } else {
                l.text("Valitse henkilö", "Select a person")
            },
            f.width().saturating_sub(1),
            Style::Bold,
        );
        let rows = f.height().saturating_sub(3);
        let start = (at + 1_usize).saturating_sub(rows);
        for (i, (_, label)) in entries.iter().enumerate().skip(start).take(rows) {
            let y = i - start + 2;
            f.put(1, y, if at == i { "▌" } else { " " }, 1, Style::Bold);
            f.put(
                3,
                y,
                label,
                f.width().saturating_sub(3),
                if at == i { Style::Bold } else { Style::Normal },
            );
        }
        f.put(
            1,
            f.height().saturating_sub(1),
            l.text("↑↓ Valitse · Enter · Ctrl-C", "↑↓ Select · Enter · Ctrl-C"),
            f.width().saturating_sub(1),
            Style::Dim,
        );
        painter.draw(&mut term.out, f)?;
        match term.event()? {
            Input::Signal(sig) => return Ok(Selected::Cancel(Some(sig))),
            Input::Resize => painter.resize(&mut term.out, size()?)?,
            Input::Key(k) if ctrl(k, 'c') || k.code == KeyCode::Esc => {
                return Ok(Selected::Cancel(ctrl(k, 'c').then_some(SIGINT as u8)))
            }
            Input::Key(k) if rows > 0 => match k.code {
                KeyCode::Up => at = at.checked_sub(1).unwrap_or(entries.len() - 1),
                KeyCode::Down | KeyCode::Tab => at = (at + 1) % entries.len(),
                KeyCode::Enter if at == new => {
                    return if let Some(id) = id {
                        Ok(Selected::Id(id.into()))
                    } else {
                        enter_id(term, painter, l)
                    }
                }
                KeyCode::Enter if at == new + 1 => return Ok(Selected::Cancel(None)),
                KeyCode::Enter => return Ok(Selected::Id(entries[at].0.into())),
                _ => {}
            },
            _ => {}
        }
    }
}

fn enter_id(term: &mut Terminal, painter: &mut Painter, l: Language) -> io::Result<Selected> {
    let mut id = String::new();
    let mut pos = 0;
    let mut invalid = false;
    loop {
        let (w, h) = painter.size();
        let mut f = Frame::new(w, h);
        let w = f.width().saturating_sub(2);
        f.put(
            1,
            0,
            l.text("Anna uuden henkilön tunniste", "Enter the new person's id"),
            w,
            Style::Bold,
        );
        let (value, col) = draw::viewport(&id, pos, w);
        let visible = if aggountant_model::contains_sensitive_identifier(&id) {
            "••••"
        } else {
            value
        };
        f.put(1, 2, visible, w, Style::Normal);
        f.cursor = Some((1 + col, 2));
        if invalid {
            f.put(
                1,
                3,
                l.text(
                    "Käytä nimeä tai lyhyttä tunnistetta.",
                    "Use a name or short identifier.",
                ),
                w,
                Style::Bold,
            );
        }
        painter.draw(&mut term.out, f)?;
        match term.event()? {
            Input::Resize => painter.resize(&mut term.out, size()?)?,
            Input::Signal(sig) => return Ok(Selected::Cancel(Some(sig))),
            Input::Key(k) if ctrl(k, 'c') || k.code == KeyCode::Esc => {
                return Ok(Selected::Cancel(ctrl(k, 'c').then_some(SIGINT as u8)))
            }
            Input::Key(k) if k.code == KeyCode::Enter => {
                if validate_id(&id).is_ok() {
                    return Ok(Selected::Id(id));
                }
                invalid = true;
            }
            Input::Key(k) => {
                let (v, next) = edit_key(&id, pos, k, false);
                if let Some(v) = v {
                    id = v;
                    invalid = false;
                }
                pos = next;
            }
            Input::Paste(paste) => {
                if let Some((v, next)) = insert(&id, pos, &paste, false, false) {
                    id = v;
                    pos = next;
                    invalid = false;
                }
            }
            Input::Idle => {}
        }
    }
}

pub(super) fn reveal(
    term: &mut Terminal,
    record: &EmployeeState,
    l: Language,
) -> Result<Option<u8>, CliError> {
    (|| -> io::Result<_> {
        if let Some(sig) = term.signal() {
            return Ok(Some(sig));
        }
        let mut painter = Painter::new(size()?);
        let until = Instant::now() + REVEAL_FOR;
        while Instant::now() < until {
            let (w, h) = painter.size();
            let mut f = Frame::new(w, h);
            let w = f.width().saturating_sub(2);
            f.put(
                1,
                0,
                l.text(
                    "Näkyvissä 20 s · Enter piilottaa",
                    "Visible for 20 s · Enter hides",
                ),
                w,
                Style::Bold,
            );
            f.put(1, 2, Field::Hetu.label(l), w, Style::Dim);
            f.wrap(1, 3, &record.hetu, w, 2, Style::Reveal);
            f.put(1, 5, Field::Iban.label(l), w, Style::Dim);
            f.wrap(
                1,
                6,
                record.iban.as_deref().unwrap_or("–"),
                w,
                3,
                Style::Reveal,
            );
            painter.draw(&mut term.out, f)?;
            match term.event()? {
                Input::Resize => painter.resize(&mut term.out, size()?)?,
                Input::Signal(sig) => return Ok(Some(sig)),
                Input::Key(k) if ctrl(k, 'c') => return Ok(Some(SIGINT as u8)),
                Input::Key(k)
                    if ctrl(k, 'o') || matches!(k.code, KeyCode::Enter | KeyCode::Esc) =>
                {
                    break
                }
                _ => {}
            }
        }
        Ok(None)
    })()
    .map_err(io_error)
}
