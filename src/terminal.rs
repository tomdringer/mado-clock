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
            // An unknown name is reported with the other clock.toml warnings.
            _ => AUTO_FONTS.to_vec(),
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

// ── Weather art ───────────────────────────────────────────────────────────────
//
// Pictures from wego (https://github.com/schachmat/wego), the art wttr.in uses.
// Copyright (c) 2014-2017 teichm@in.tum.de, ISC licence: see LICENSE-wego.
// Each line is a list of spans: (256-colour, bold, text); colour 0 = default.

pub type Span = (u8, bool, &'static str);
pub type Art  = &'static [&'static [Span]];

const UNKNOWN: Art = &[
    &[(0, false, "    .-.      ")],
    &[(0, false, "     __)     ")],
    &[(0, false, "    (        ")],
    &[(0, false, "     `-᾿     ")],
    &[(0, false, "      •      ")],
];
const CLOUDY: Art = &[
    &[(0, false, "             ")],
    &[(250, false, "     .--.    ")],
    &[(250, false, "  .-(    ).  ")],
    &[(250, false, " (___.__)__) ")],
    &[(0, false, "             ")],
];
const FOG: Art = &[
    &[(0, false, "             ")],
    &[(251, false, " _ - _ - _ - ")],
    &[(251, false, "  _ - _ - _  ")],
    &[(251, false, " _ - _ - _ - ")],
    &[(0, false, "             ")],
];
const HEAVY_RAIN: Art = &[
    &[(244, true, "     .-.     ")],
    &[(244, true, "    (   ).   ")],
    &[(244, true, "   (___(__)  ")],
    &[(33, true, "  ‚ʻ‚ʻ‚ʻ‚ʻ   ")],
    &[(33, true, "  ‚ʻ‚ʻ‚ʻ‚ʻ   ")],
];
const HEAVY_SHOWERS: Art = &[
    &[(226, false, " _`/\"\""), (244, true, ".-.    ")],
    &[(226, false, "  ,\\_"), (244, true, "(   ).  ")],
    &[(226, false, "   /"), (244, true, "(___(__) ")],
    &[(33, true, "   ‚ʻ‚ʻ‚ʻ‚ʻ  ")],
    &[(33, true, "   ‚ʻ‚ʻ‚ʻ‚ʻ  ")],
];
const HEAVY_SNOW: Art = &[
    &[(244, true, "     .-.     ")],
    &[(244, true, "    (   ).   ")],
    &[(244, true, "   (___(__)  ")],
    &[(255, true, "   * * * *   ")],
    &[(255, true, "  * * * *    ")],
];
const HEAVY_SNOW_SHOWERS: Art = &[
    &[(226, false, " _`/\"\""), (244, true, ".-.    ")],
    &[(226, false, "  ,\\_"), (244, true, "(   ).  ")],
    &[(226, false, "   /"), (244, true, "(___(__) ")],
    &[(255, true, "    * * * *  ")],
    &[(255, true, "   * * * *   ")],
];
const LIGHT_RAIN: Art = &[
    &[(250, false, "     .-.     ")],
    &[(250, false, "    (   ).   ")],
    &[(250, false, "   (___(__)  ")],
    &[(111, false, "    ʻ ʻ ʻ ʻ  ")],
    &[(111, false, "   ʻ ʻ ʻ ʻ   ")],
];
const LIGHT_SHOWERS: Art = &[
    &[(226, false, " _`/\"\""), (250, false, ".-.    ")],
    &[(226, false, "  ,\\_"), (250, false, "(   ).  ")],
    &[(226, false, "   /"), (250, false, "(___(__) ")],
    &[(111, false, "     ʻ ʻ ʻ ʻ ")],
    &[(111, false, "    ʻ ʻ ʻ ʻ  ")],
];
const LIGHT_SLEET: Art = &[
    &[(250, false, "     .-.     ")],
    &[(250, false, "    (   ).   ")],
    &[(250, false, "   (___(__)  ")],
    &[(111, false, "    ʻ "), (255, false, "*"), (111, false, " ʻ "), (255, false, "*  ")],
    &[(255, false, "   *"), (111, false, " ʻ "), (255, false, "*"), (111, false, " ʻ   ")],
];
const LIGHT_SLEET_SHOWERS: Art = &[
    &[(226, false, " _`/\"\""), (250, false, ".-.    ")],
    &[(226, false, "  ,\\_"), (250, false, "(   ).  ")],
    &[(226, false, "   /"), (250, false, "(___(__) ")],
    &[(111, false, "     ʻ "), (255, false, "*"), (111, false, " ʻ "), (255, false, "* ")],
    &[(255, false, "    *"), (111, false, " ʻ "), (255, false, "*"), (111, false, " ʻ  ")],
];
const LIGHT_SNOW: Art = &[
    &[(250, false, "     .-.     ")],
    &[(250, false, "    (   ).   ")],
    &[(250, false, "   (___(__)  ")],
    &[(255, false, "    *  *  *  ")],
    &[(255, false, "   *  *  *   ")],
];
const LIGHT_SNOW_SHOWERS: Art = &[
    &[(226, false, " _`/\"\""), (250, false, ".-.    ")],
    &[(226, false, "  ,\\_"), (250, false, "(   ).  ")],
    &[(226, false, "   /"), (250, false, "(___(__) ")],
    &[(255, false, "     *  *  * ")],
    &[(255, false, "    *  *  *  ")],
];
const PARTLY_CLOUDY: Art = &[
    &[(226, false, "   \\__/"), (0, false, "      ")],
    &[(226, false, " __/  "), (250, false, ".-.    ")],
    &[(226, false, "   \\_"), (250, false, "(   ).  ")],
    &[(226, false, "   /"), (250, false, "(___(__) ")],
    &[(0, false, "             ")],
];
const SUNNY: Art = &[
    &[(226, false, "    \\ . /    ")],
    &[(226, false, "   - .-. -   ")],
    &[(226, false, "  ‒ (   ) ‒  ")],
    &[(226, false, "   . `-᾿ .   ")],
    &[(226, false, "    / ' \\    ")],
];
const THUNDERY_HEAVY_RAIN: Art = &[
    &[(244, true, "     .-.     ")],
    &[(244, true, "    (   ).   ")],
    &[(244, true, "   (___(__)  ")],
    &[(33, true, "  ‚ʻ"), (228, true, "⚡"), (33, true, "ʻ‚"), (228, true, "⚡"), (33, true, "‚ʻ   ")],
    &[(33, true, "  ‚ʻ‚ʻ"), (228, true, "⚡"), (33, true, "ʻ‚ʻ   ")],
];
const THUNDERY_SHOWERS: Art = &[
    &[(226, false, " _`/\"\""), (250, false, ".-.    ")],
    &[(226, false, "  ,\\_"), (250, false, "(   ).  ")],
    &[(226, false, "   /"), (250, false, "(___(__) ")],
    &[(228, false, "    ⚡"), (111, false, "ʻ ʻ"), (228, false, "⚡"), (111, false, "ʻ ʻ ")],
    &[(111, false, "    ʻ ʻ ʻ ʻ  ")],
];
const THUNDERY_SNOW_SHOWERS: Art = &[
    &[(226, false, " _`/\"\""), (250, false, ".-.    ")],
    &[(226, false, "  ,\\_"), (250, false, "(   ).  ")],
    &[(226, false, "   /"), (250, false, "(___(__) ")],
    &[(255, false, "     *"), (228, false, "⚡"), (255, false, " *"), (228, false, "⚡"), (255, false, " * ")],
    &[(255, false, "    *  *  *  ")],
];
const VERY_CLOUDY: Art = &[
    &[(0, false, "             ")],
    &[(244, true, "     .--.    ")],
    &[(244, true, "  .-(    ).  ")],
    &[(244, true, " (___.__)__) ")],
    &[(0, false, "             ")],
];

/// Picture for a wttr.in weather code, mapped as wego maps it.
pub fn weather_art(code: u16) -> Art {
    match code {
        113                         => SUNNY,
        116                         => PARTLY_CLOUDY,
        119                         => CLOUDY,
        122                         => VERY_CLOUDY,
        143 | 248 | 260             => FOG,
        176 | 263 | 353             => LIGHT_SHOWERS,
        179 | 362 | 365 | 374       => LIGHT_SLEET_SHOWERS,
        182 | 185 | 281 | 284 | 311 | 314 | 317 | 350 | 377 => LIGHT_SLEET,
        200 | 386                   => THUNDERY_SHOWERS,
        227 | 320                   => LIGHT_SNOW,
        230 | 329 | 332 | 338       => HEAVY_SNOW,
        266 | 293 | 296             => LIGHT_RAIN,
        299 | 305 | 356             => HEAVY_SHOWERS,
        302 | 308 | 359             => HEAVY_RAIN,
        323 | 326 | 368             => LIGHT_SNOW_SHOWERS,
        335 | 371 | 395             => HEAVY_SNOW_SHOWERS,
        389                         => THUNDERY_HEAVY_RAIN,
        392                         => THUNDERY_SNOW_SHOWERS,
        _                           => UNKNOWN,
    }
}

/// The plain text of one picture line.
fn art_text(spans: &[Span]) -> String { spans.iter().map(|s| s.2).collect() }

// ── Layout ────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone { Time, Art, Normal, Dim, Warn }

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Line { pub text: String, pub tone: Tone, pub spans: &'static [Span] }

impl Line {
    fn new(text: impl Into<String>, tone: Tone) -> Self { Line { text: text.into(), tone, spans: &[] } }
}

/// A full screen: lines already centred horizontally and padded vertically.
pub type Frame = Vec<Line>;

/// Display width in terminal columns: the lightning bolt is two wide.
fn width(s: &str) -> usize { s.chars().map(|c| if c == '⚡' { 2 } else { 1 }).sum() }

/// The start of `s` that fits in `cols` columns.
fn clip(s: &str, cols: usize) -> String {
    let mut w = 0;
    s.chars().take_while(|&c| { w += if c == '⚡' { 2 } else { 1 }; w <= cols }).collect()
}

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
///
/// The weather picture is drawn only when it fits beside big digits; on a
/// small pane it gives way to the one-line glyph, so the time stays large.
pub fn layout(cols: usize, rows: usize, time: &str, date: &str,
              weather: Option<&WeatherData>, fonts: &Fonts) -> Frame {
    if cols == 0 || rows == 0 { return Vec::new(); }
    let art = weather.map(|w| w.art).filter(|a| a.iter().all(|l| width(&art_text(l)) <= cols));
    if let Some(art) = art {
        if let Some(frame) = layout_with(cols, rows, time, date, weather, Some(art), fonts) {
            return frame;
        }
    }
    // Without a picture there is always a layout: the time falls back to plain text.
    layout_with(cols, rows, time, date, weather, None, fonts).unwrap_or_default()
}

/// One attempt at a layout. With `art`, gives up (None) unless big digits
/// and the whole picture both fit.
fn layout_with(cols: usize, rows: usize, time: &str, date: &str,
               weather: Option<&WeatherData>, art: Option<Art>, fonts: &Fonts) -> Option<Frame> {
    let (digits, suffix) = split_suffix(time);

    // Rows the text below the big time needs: suffix, gap, date, gap, then the
    // weather (picture, temperature, location).
    let wx_rows = match (weather, art) {
        (None, _)          => 0,
        (Some(_), None)    => 3,
        (Some(_), Some(a)) => 3 + a.len(),
    };
    let below = suffix.map_or(0, |_| 1) + 2 + wx_rows;
    let max_big = rows.saturating_sub(below);

    let mut body: Vec<Line> = Vec::new();
    match fonts.fit(digits, cols, max_big) {
        None if art.is_some() => return None,
        Some(big) => {
            body.extend(big.iter().map(|l| Line::new(l.clone(), Tone::Time)));
            if let Some(s) = suffix {
                body.push(Line::new(s.to_string(), Tone::Normal));
            }
        }
        None => body.push(Line::new(time.to_string(), Tone::Time)),
    }

    body.push(Line::new(String::new(), Tone::Normal));
    body.push(Line::new(date.to_string(), Tone::Normal));

    if let Some(wx) = weather {
        body.push(Line::new(String::new(), Tone::Normal));
        match art {
            Some(a) => {
                body.extend(a.iter().map(|&spans| Line { text: art_text(spans), tone: Tone::Art, spans }));
                body.push(Line::new(wx.temp.clone(), Tone::Normal));
            }
            None => body.push(Line::new(format!("{}  {}", wx.icon, wx.temp), Tone::Normal)),
        }
        if !wx.loc.is_empty() {
            body.push(Line::new(wx.loc.clone(), Tone::Dim));
        }
    }

    // Wrap the small text (date, location) on narrow panes.
    let body: Vec<Line> = body.into_iter().flat_map(|l| {
        if matches!(l.tone, Tone::Time | Tone::Art) || width(&l.text) <= cols { return vec![l]; }
        wrap(&l.text, cols).into_iter().map(|text| Line::new(text, l.tone)).collect()
    }).collect();
    let mut body = body;
    if art.is_some() && body.len() > rows { return None; }
    body.truncate(rows);

    // Centre the big time and the weather picture each as one block (so their
    // rows stay aligned), and every other line on its own.
    let pad = |tone: Tone| {
        let w = body.iter().filter(|l| l.tone == tone).map(|l| width(&l.text)).max().unwrap_or(0);
        " ".repeat(cols.saturating_sub(w) / 2)
    };
    let (big_pad, art_pad) = (pad(Tone::Time), pad(Tone::Art));
    let top = (rows - body.len()) / 2;

    let mut frame: Frame = (0..top).map(|_| Line::new("", Tone::Normal)).collect();
    frame.extend(body.into_iter().map(|l| {
        let text = match l.tone {
            Tone::Time => clip(&format!("{big_pad}{}", l.text), cols),
            Tone::Art  => clip(&format!("{art_pad}{}", l.text), cols),
            _          => centre(&l.text, cols),
        };
        Line { text, ..l }
    }));
    Some(frame)
}

/// The clock with clock.toml's warnings at the bottom of the pane. They take
/// at most half the rows; the clock is laid out in what is left.
pub fn screen(cols: usize, rows: usize, time: &str, date: &str, weather: Option<&WeatherData>,
              fonts: &Fonts, warnings: &[String]) -> Frame {
    if cols == 0 || rows == 0 { return Vec::new(); }
    let mut notes: Vec<Line> = warnings.iter()
        .flat_map(|w| wrap(w, cols))
        .map(|text| Line::new(text, Tone::Warn))
        .collect();
    notes.truncate(rows / 2);
    let mut frame = layout(cols, rows - notes.len(), time, date, weather, fonts);
    if !notes.is_empty() {
        frame.resize(rows - notes.len(), Line::new("", Tone::Normal));
        frame.extend(notes);
    }
    frame
}

// ── Drawing ───────────────────────────────────────────────────────────────────

/// Clear attributes and colours. A reset clears the background too, so put
/// the configured one back.
fn reset(out: &mut impl Write, bg: Option<style::Color>) -> io::Result<()> {
    queue!(out, style::SetAttribute(style::Attribute::Reset), style::ResetColor)?;
    if let Some(c) = bg { queue!(out, style::SetBackgroundColor(c))?; }
    Ok(())
}

fn draw(out: &mut impl Write, frame: &Frame, cols: u16, bg: Option<style::Color>) -> io::Result<()> {
    reset(out, bg)?;
    queue!(out, terminal::Clear(terminal::ClearType::All))?;
    if bg.is_some() {
        // Paint every cell, rather than relying on the clear to use the colour.
        let blank = " ".repeat(cols as usize);
        let (_, rows) = terminal::size().unwrap_or((cols, frame.len() as u16));
        for row in 0..rows.max(frame.len() as u16) {
            queue!(out, cursor::MoveTo(0, row), style::Print(&blank))?;
        }
    }
    for (row, line) in frame.iter().enumerate() {
        if line.text.is_empty() { continue; }
        queue!(out, cursor::MoveTo(0, row as u16))?;
        match line.tone {
            Tone::Time => {
                queue!(out, style::SetAttribute(style::Attribute::Bold), style::Print(&line.text))?;
                reset(out, bg)?;
            }
            Tone::Normal => queue!(out, style::Print(&line.text))?,
            // The picture's own colours; it was padded with spaces to centre it.
            Tone::Art => {
                let pad = width(&line.text) - width(&art_text(line.spans)).min(width(&line.text));
                queue!(out, cursor::MoveTo(pad as u16, row as u16))?;
                for &(colour, bold, text) in line.spans {
                    if colour != 0 { queue!(out, style::SetForegroundColor(style::Color::AnsiValue(colour)))?; }
                    if bold { queue!(out, style::SetAttribute(style::Attribute::Bold))?; }
                    queue!(out, style::Print(text))?;
                    reset(out, bg)?;
                }
            }
            Tone::Warn => {
                queue!(out, style::SetForegroundColor(style::Color::Yellow), style::Print(&line.text))?;
                reset(out, bg)?;
            }
            Tone::Dim => {
                queue!(out, style::SetForegroundColor(style::Color::DarkGrey), style::Print(&line.text))?;
                reset(out, bg)?;
            }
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
        let _ = execute!(io::stdout(), style::ResetColor, cursor::Show, terminal::LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

/// Run until Ctrl-C, or until the terminal goes away (Mado closes the pane).
pub fn run(cfg: &ClockConfig, weather: Arc<Mutex<Option<WeatherData>>>) -> io::Result<()> {
    let fonts = Fonts::new(&cfg.terminal_font);
    let bg = cfg.background_rgb().map(|[r, g, b]| style::Color::Rgb { r, g, b });
    let _screen = Screen::enter()?;
    let mut out = io::BufWriter::new(io::stdout());
    let mut last: Option<Frame> = None;

    loop {
        let (cols, rows) = terminal::size()?;
        let now  = Local::now();
        let time = now.format(cfg.time_fmt()).to_string();
        let date = now.format(cfg.date_fmt()).to_string();
        let wx   = weather.lock().unwrap().clone();

        let frame = screen(cols as usize, rows as usize, &time, &date, wx.as_ref(), &fonts, &cfg.warnings);
        if last.as_ref() != Some(&frame) {
            draw(&mut out, &frame, cols, bg)?;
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
        WeatherData { icon: "\u{E30D}", art: SUNNY, temp: "15°C".into(), loc: "London".into() }
    }

    fn texts(f: &Frame) -> Vec<String> { f.iter().map(|l| l.text.trim().to_string()).collect() }

    #[test]
    fn split_suffix_handles_12h_and_24h() {
        assert_eq!(split_suffix("14:30"), ("14:30", None));
        assert_eq!(split_suffix("02:30 PM"), ("02:30", Some("PM")));
    }

    #[test]
    fn warnings_sit_at_the_bottom() {
        let warn = vec!["clock.toml: unknown setting 'cation', did you mean 'location'?".to_string()];
        let f = screen(30, 20, "14:32", "Friday, 11 December", None, &Fonts::new("auto"), &warn);
        assert_eq!(f.len(), 20);
        let notes: Vec<&Line> = f.iter().filter(|l| l.tone == Tone::Warn).collect();
        assert!(notes.len() >= 2, "long warning wraps");
        assert_eq!(f.last().unwrap().tone, Tone::Warn);
        assert!(f.iter().any(|l| l.tone == Tone::Time), "clock still drawn");
    }

    #[test]
    fn warnings_take_at_most_half_the_pane() {
        let warn: Vec<String> = (0..20).map(|i| format!("warning {i}")).collect();
        let f = screen(30, 10, "14:32", "Fri", None, &Fonts::new("auto"), &warn);
        assert_eq!(f.iter().filter(|l| l.tone == Tone::Warn).count(), 5);
    }

    #[test]
    fn no_warnings_is_the_plain_layout() {
        let fonts = Fonts::new("auto");
        assert_eq!(screen(30, 20, "14:32", "Fri", None, &fonts, &[]),
                   layout(30, 20, "14:32", "Fri", None, &fonts));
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

    #[test]
    fn big_pane_draws_the_weather_picture() {
        let f = layout(80, 30, "14:30", "Sunday", Some(&wx()), &Fonts::new("auto"));
        let art: Vec<_> = f.iter().filter(|l| l.tone == Tone::Art).collect();
        assert_eq!(art.len(), SUNNY.len());
        assert!(texts(&f).contains(&"15°C".to_string()));
        assert!(!texts(&f).iter().any(|t| t.contains('\u{E30D}')));
    }

    #[test]
    fn short_pane_falls_back_to_the_glyph() {
        let f = layout(80, 12, "14:30", "Sunday", Some(&wx()), &Fonts::new("auto"));
        assert!(f.iter().all(|l| l.tone != Tone::Art));
        assert!(texts(&f).contains(&"\u{E30D}  15°C".to_string()));
        assert!(f.len() <= 12);
    }

    #[test]
    fn picture_lines_stay_aligned() {
        let f = layout(80, 30, "14:30", "Sunday", Some(&wx()), &Fonts::new("auto"));
        let pads: Vec<usize> = f.iter().filter(|l| l.tone == Tone::Art)
            .map(|l| width(&l.text) - width(&art_text(l.spans))).collect();
        assert!(pads.windows(2).all(|w| w[0] == w[1]), "{pads:?}");
    }

    #[test]
    fn every_wttr_code_has_a_picture() {
        let codes = [113, 116, 119, 122, 143, 176, 179, 182, 185, 200, 227, 230, 248, 260, 263,
                     266, 281, 284, 293, 296, 299, 302, 305, 308, 311, 314, 317, 320, 323, 326,
                     329, 332, 335, 338, 350, 353, 356, 359, 362, 365, 368, 371, 374, 377, 386,
                     389, 392, 395];
        for c in codes {
            assert_ne!(weather_art(c), UNKNOWN, "code {c} has no picture");
        }
        assert_eq!(weather_art(0), UNKNOWN);
    }

    #[test]
    fn pictures_are_five_lines_and_fit_a_narrow_pane() {
        for c in [0, 113, 116, 119, 122, 143, 176, 179, 182, 200, 227, 230, 266, 299, 302, 323, 335, 389, 392] {
            let a = weather_art(c);
            assert_eq!(a.len(), 5, "code {c}");
            assert!(a.iter().all(|l| width(&art_text(l)) <= 16), "code {c}");
        }
    }
}
