// Terminal (ANSI) mode: draws the clock as text, so it can run as a Mado
// terminal plugin (any `kind` other than "pixel") or in any terminal.
//
// The time is drawn in large letters with figlet-rs, picking the biggest font
// that fits the pane. The screen is only repainted when what is shown changes
// (once a minute for an HH:MM clock, or on resize), so a text selection made
// in the host terminal is not wiped out every second.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Local;
use crossterm::{cursor, event, execute, queue, style, terminal};
use figlet_rs::{FIGlet, Toilet};

use crate::{ClockConfig, WeatherData};

// ── Fonts ─────────────────────────────────────────────────────────────────────

/// Names accepted by `terminal_font` in clock.toml.
pub const FONT_NAMES: &[&str] = &[
    "mono12", "mono9", "big", "standard", "slant", "small", "smblock", "future", "wideterm",
];

/// Fonts tried in order when `terminal_font` is "auto": largest first.
const AUTO_FONTS: &[&str] = &["mono9", "standard", "future"];

enum BigFont { Figlet(FIGlet), Toilet(Toilet) }

impl BigFont {
    fn load(name: &str) -> Option<Self> {
        let f = match name {
            "standard" => BigFont::Figlet(FIGlet::standard().ok()?),
            "small"    => BigFont::Figlet(FIGlet::small().ok()?),
            "big"      => BigFont::Figlet(FIGlet::big().ok()?),
            "slant"    => BigFont::Figlet(FIGlet::slant().ok()?),
            "smblock"  => BigFont::Toilet(Toilet::smblock().ok()?),
            "mono12"   => BigFont::Toilet(Toilet::mono12().ok()?),
            "mono9"    => BigFont::Toilet(Toilet::mono9().ok()?),
            "future"   => BigFont::Toilet(Toilet::future().ok()?),
            "wideterm" => BigFont::Toilet(Toilet::wideterm().ok()?),
            _          => return None,
        };
        Some(f)
    }

    /// Render `text` as trimmed lines (blank top/bottom rows and the common
    /// left/right padding removed, so centring is accurate).
    fn render(&self, text: &str) -> Option<Vec<String>> {
        let s = match self {
            BigFont::Figlet(f) => f.convert(text)?.to_string(),
            BigFont::Toilet(f) => f.convert(text)?.to_string(),
        };
        Some(trim_block(&s))
    }
}

fn trim_block(s: &str) -> Vec<String> {
    let rows: Vec<Vec<char>> = s.lines().map(|l| l.chars().collect()).collect();
    let blank = |r: &Vec<char>| r.iter().all(|c| *c == ' ');
    let first = rows.iter().position(|r| !blank(r));
    let last  = rows.iter().rposition(|r| !blank(r));
    let (Some(first), Some(last)) = (first, last) else { return Vec::new() };
    let rows = &rows[first..=last];
    let left = rows.iter()
        .filter_map(|r| r.iter().position(|c| *c != ' '))
        .min().unwrap_or(0);
    rows.iter()
        .map(|r| r.iter().skip(left).collect::<String>().trim_end().to_string())
        .collect()
}

pub struct Fonts { fonts: Vec<BigFont> }

impl Fonts {
    /// `name` is "auto" (or empty), "plain", or one of FONT_NAMES.
    pub fn new(name: &str) -> Self {
        let name = name.trim().to_lowercase();
        let names: Vec<&str> = match name.as_str() {
            "" | "auto" => AUTO_FONTS.to_vec(),
            "plain"     => Vec::new(),
            n if FONT_NAMES.contains(&n) => vec![n],
            other => {
                eprintln!("mado-clock: unknown terminal_font '{other}', using auto");
                AUTO_FONTS.to_vec()
            }
        };
        Fonts { fonts: names.into_iter().filter_map(BigFont::load).collect() }
    }

    /// The largest rendering of `text` that fits `cols` x `max_rows`.
    fn fit(&self, text: &str, cols: usize, max_rows: usize) -> Option<Vec<String>> {
        self.fonts.iter()
            .filter_map(|f| f.render(text))
            .find(|lines| lines.len() <= max_rows && lines.iter().all(|l| width(l) <= cols))
    }
}

// ── Layout ────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone { Time, Normal, Dim }

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Line { pub text: String, pub tone: Tone }

/// A full screen: lines already centred horizontally and padded vertically.
pub type Frame = Vec<Line>;

fn width(s: &str) -> usize { s.chars().count() }

fn centre(text: &str, cols: usize) -> String {
    let w = width(text);
    if w >= cols { return text.chars().take(cols).collect(); }
    format!("{}{}", " ".repeat((cols - w) / 2), text)
}

/// Word-wrap `text` to `cols`; words longer than a line are cut.
fn wrap(text: &str, cols: usize) -> Vec<String> {
    if width(text) <= cols { return vec![text.to_string()]; }
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let word: String = word.chars().take(cols).collect();
        if cur.is_empty() {
            cur = word;
        } else if width(&cur) + 1 + width(&word) <= cols {
            cur.push(' ');
            cur.push_str(&word);
        } else {
            out.push(std::mem::take(&mut cur));
            cur = word;
        }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

/// Split "02:30 PM" into ("02:30", Some("PM")); "14:30" into ("14:30", None).
fn split_suffix(time: &str) -> (&str, Option<&str>) {
    match time.find(|c: char| !(c.is_ascii_digit() || c == ':')) {
        Some(i) => {
            let rest = time[i..].trim();
            (time[..i].trim_end(), if rest.is_empty() { None } else { Some(rest) })
        }
        None => (time, None),
    }
}

/// Build the frame for a `cols` x `rows` terminal. Pure, so it is unit-tested.
pub fn layout(cols: usize, rows: usize, time: &str, date: &str,
              weather: Option<&WeatherData>, fonts: &Fonts) -> Frame {
    if cols == 0 || rows == 0 { return Vec::new(); }

    let (digits, suffix) = split_suffix(time);

    // Rows the text below the big time needs: suffix, gap, date, gap, weather (2).
    let below = suffix.map_or(0, |_| 1) + 2 + if weather.is_some() { 3 } else { 0 };
    let max_big = rows.saturating_sub(below);

    let mut body: Vec<Line> = Vec::new();
    match fonts.fit(digits, cols, max_big) {
        Some(big) => {
            body.extend(big.iter().map(|l| Line { text: l.clone(), tone: Tone::Time }));
            if let Some(s) = suffix {
                body.push(Line { text: s.to_string(), tone: Tone::Normal });
            }
        }
        None => body.push(Line { text: time.to_string(), tone: Tone::Time }),
    }

    body.push(Line { text: String::new(), tone: Tone::Normal });
    body.push(Line { text: date.to_string(), tone: Tone::Normal });

    if let Some(wx) = weather {
        body.push(Line { text: String::new(), tone: Tone::Normal });
        body.push(Line { text: format!("{}  {}", wx.icon, wx.temp), tone: Tone::Normal });
        if !wx.loc.is_empty() {
            body.push(Line { text: wx.loc.clone(), tone: Tone::Dim });
        }
    }

    // Wrap the small text (date, location) on narrow panes.
    let body: Vec<Line> = body.into_iter().flat_map(|l| {
        if l.tone == Tone::Time || width(&l.text) <= cols { return vec![l]; }
        wrap(&l.text, cols).into_iter().map(|text| Line { text, tone: l.tone }).collect()
    }).collect();
    let mut body = body;
    body.truncate(rows);

    // Centre the big time as one block (so its rows stay aligned), and every
    // other line on its own.
    let big_w = body.iter().filter(|l| l.tone == Tone::Time).map(|l| width(&l.text)).max().unwrap_or(0);
    let big_pad = " ".repeat(cols.saturating_sub(big_w) / 2);
    let top = (rows - body.len()) / 2;

    let mut frame: Frame = (0..top).map(|_| Line { text: String::new(), tone: Tone::Normal }).collect();
    frame.extend(body.into_iter().map(|l| {
        let text = if l.tone == Tone::Time {
            let t: String = format!("{big_pad}{}", l.text);
            t.chars().take(cols).collect()
        } else {
            centre(&l.text, cols)
        };
        Line { text, tone: l.tone }
    }));
    frame
}

// ── Drawing ───────────────────────────────────────────────────────────────────

fn draw(out: &mut impl Write, frame: &Frame) -> io::Result<()> {
    queue!(out, terminal::Clear(terminal::ClearType::All))?;
    for (row, line) in frame.iter().enumerate() {
        if line.text.is_empty() { continue; }
        queue!(out, cursor::MoveTo(0, row as u16))?;
        match line.tone {
            Tone::Time => queue!(out,
                style::SetAttribute(style::Attribute::Bold),
                style::Print(&line.text),
                style::SetAttribute(style::Attribute::Reset))?,
            Tone::Normal => queue!(out, style::Print(&line.text))?,
            Tone::Dim => queue!(out,
                style::SetForegroundColor(style::Color::DarkGrey),
                style::Print(&line.text),
                style::ResetColor)?,
        }
    }
    out.flush()
}

/// Puts the terminal back as it was, even on panic or early return.
struct Screen;

impl Screen {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        execute!(io::stdout(), terminal::EnterAlternateScreen, cursor::Hide)?;
        Ok(Screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), cursor::Show, terminal::LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

/// Run until Ctrl-C, or until the terminal goes away (Mado closes the pane).
pub fn run(cfg: &ClockConfig, weather: Arc<Mutex<Option<WeatherData>>>) -> io::Result<()> {
    let fonts = Fonts::new(&cfg.terminal_font);
    let _screen = Screen::enter()?;
    let mut out = io::BufWriter::new(io::stdout());
    let mut last: Option<Frame> = None;

    loop {
        let (cols, rows) = terminal::size()?;
        let now  = Local::now();
        let time = now.format(cfg.time_fmt()).to_string();
        let date = now.format(cfg.date_fmt()).to_string();
        let wx   = weather.lock().unwrap().clone();

        let frame = layout(cols as usize, rows as usize, &time, &date, wx.as_ref(), &fonts);
        if last.as_ref() != Some(&frame) {
            draw(&mut out, &frame)?;
            last = Some(frame);
        }

        // Wait up to 250 ms for input or a resize; a resize just loops round.
        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                event::Event::Key(k)
                    if k.kind == event::KeyEventKind::Press
                        && k.modifiers.contains(event::KeyModifiers::CONTROL)
                        && matches!(k.code, event::KeyCode::Char('c') | event::KeyCode::Char('d')) =>
                {
                    return Ok(());
                }
                event::Event::Resize(..) => last = None,
                _ => {}
            }
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn wx() -> WeatherData {
        WeatherData { icon: "\u{E30D}", temp: "15°C".into(), loc: "London".into() }
    }

    fn texts(f: &Frame) -> Vec<String> { f.iter().map(|l| l.text.trim().to_string()).collect() }

    #[test]
    fn split_suffix_handles_12h_and_24h() {
        assert_eq!(split_suffix("14:30"), ("14:30", None));
        assert_eq!(split_suffix("02:30 PM"), ("02:30", Some("PM")));
    }

    #[test]
    fn wrap_breaks_on_words() {
        assert_eq!(wrap("Friday, 11 December", 12), vec!["Friday, 11", "December"]);
        assert_eq!(wrap("short", 12), vec!["short"]);
        assert_eq!(wrap("Supercalifragilistic", 5), vec!["Super"]);
    }

    #[test]
    fn narrow_pane_wraps_the_date() {
        let f = layout(12, 12, "14:32", "Friday, 11 December", None, &Fonts::new("auto"));
        let t = texts(&f);
        assert!(t.contains(&"Friday, 11".to_string()) && t.contains(&"December".to_string()));
    }

    #[test]
    fn trim_block_strips_padding() {
        assert_eq!(trim_block("     \n  ab \n   c\n    \n"), vec!["ab", " c"]);
    }

    #[test]
    fn wide_pane_uses_the_biggest_font() {
        let fonts = Fonts::new("auto");
        let f = layout(40, 24, "14:32", "Friday, 11 December", Some(&wx()), &fonts);
        let big = f.iter().filter(|l| l.tone == Tone::Time).count();
        assert!(big >= 5, "expected mono9 (6 rows), got {big}");
        let t = texts(&f);
        assert!(t.contains(&"Friday, 11 December".to_string()));
        assert!(t.contains(&"London".to_string()));
        assert!(f.iter().all(|l| width(&l.text) <= 40));
        assert!(f.len() <= 24);
    }

    #[test]
    fn narrow_pane_falls_back_to_smaller_fonts_then_plain() {
        let fonts = Fonts::new("auto");
        let mid = layout(25, 24, "14:32", "d", None, &fonts);
        assert!(mid.iter().filter(|l| l.tone == Tone::Time).count() > 1);
        assert!(mid.iter().all(|l| width(&l.text) <= 25));

        let tiny = layout(10, 24, "14:32", "d", None, &fonts);
        let big: Vec<_> = tiny.iter().filter(|l| l.tone == Tone::Time).collect();
        assert_eq!(big.len(), 1);
        assert_eq!(big[0].text.trim(), "14:32");
    }

    #[test]
    fn short_pane_never_overflows_rows() {
        let fonts = Fonts::new("auto");
        for rows in 1..12 {
            let f = layout(40, rows, "14:32", "Friday", Some(&wx()), &fonts);
            assert!(f.len() <= rows, "rows={rows} len={}", f.len());
        }
    }

    #[test]
    fn plain_font_draws_text_only() {
        let f = layout(80, 24, "02:30 PM", "d", None, &Fonts::new("plain"));
        let big: Vec<_> = f.iter().filter(|l| l.tone == Tone::Time).collect();
        assert_eq!(big.len(), 1);
        assert_eq!(big[0].text.trim(), "02:30 PM");
    }

    #[test]
    fn suffix_goes_under_big_digits() {
        let f = layout(40, 24, "02:30 PM", "d", None, &Fonts::new("auto"));
        let t = texts(&f);
        let pm = t.iter().position(|l| l == "PM").expect("PM line");
        assert_eq!(f[pm - 1].tone, Tone::Time);
    }

    #[test]
    fn every_named_font_loads() {
        for n in FONT_NAMES { assert!(BigFont::load(n).is_some(), "{n}"); }
    }
}
