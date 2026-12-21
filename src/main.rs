// mado-clock — clock, date and weather for the Mado sidebar.
//
// Two ways to draw it:
//   * pixel mode: RGBA frames over the Mado pixel plugin protocol
//     (`kind = "pixel"` in Mado's config.toml).
//   * terminal mode: text with large figlet digits, for a Mado terminal plugin
//     (any other `kind`) or any terminal.
//
// The mode is picked from stdout: a terminal means terminal mode, a pipe means
// pixel mode. `--terminal` or `--pixel` overrides that.

mod terminal;

use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Local;
use serde::Deserialize;

// ── Config ────────────────────────────────────────────────────────────────────

#[derive(Deserialize, Default)]
#[serde(default)]
struct ClockConfig {
    /// "12h" or "24h". Default: "24h"
    time_format: String,
    /// Weather location, e.g. "London". Empty = auto-detect from IP.
    location:    String,
    /// strftime date format. Default: "%A, %-d %B"
    date_format: String,
    /// "C", "F", or "" (auto-detect from system). Default: auto.
    temperature_unit: String,
    /// Terminal mode only: large-text font for the time. "auto" (default)
    /// picks the biggest that fits; "plain" draws normal text; or one of
    /// mono12, mono9, big, standard, slant, small, smblock, future, wideterm.
    terminal_font: String,
    /// Background colour as a hex code: "#1e1e2e", "1e1e2e" or "#123".
    /// Empty = the default (slate-900 in pixel mode, the pane's own
    /// background in terminal mode).
    background: String,
    /// Problems found in clock.toml, shown in the pane (not a setting).
    #[serde(skip)]
    warnings: Vec<String>,
}

/// Every setting clock.toml accepts.
const KNOWN_KEYS: &[&str] = &[
    "time_format", "location", "date_format", "temperature_unit", "terminal_font", "background",
];

impl ClockConfig {
    fn load() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        let path = std::path::Path::new(&home)
            .join(".config/mado/plugins/clock.toml");
        let cfg = match std::fs::read_to_string(&path) {
            Ok(content) => Self::parse(&content),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => Self { warnings: vec![format!("can't read clock.toml: {e}")], ..Self::default() },
        };
        for w in &cfg.warnings { eprintln!("mado-clock: {w}"); }
        cfg
    }

    /// Read clock.toml's text. Never fails: problems become `warnings`, and a
    /// file that can't be read as settings gives the defaults.
    fn parse(content: &str) -> Self {
        let table: toml::Table = match content.parse() {
            Ok(t) => t,
            Err(e) => return Self { warnings: vec![toml_error(content, &e)], ..Self::default() },
        };
        let mut warnings: Vec<String> = table.keys()
            .filter(|k| !KNOWN_KEYS.contains(&k.as_str()))
            .map(|k| match closest_key(k) {
                Some(known) => format!("clock.toml: unknown setting '{k}', did you mean '{known}'?"),
                None        => format!("clock.toml: unknown setting '{k}'"),
            })
            .collect();
        let mut cfg: Self = match toml::from_str(content) {
            Ok(c) => c,
            Err(e) => return Self { warnings: vec![toml_error(content, &e)], ..Self::default() },
        };
        warnings.extend(cfg.value_warnings());
        cfg.warnings = warnings;
        cfg
    }

    /// Warnings for settings whose value isn't one the clock understands.
    fn value_warnings(&self) -> Vec<String> {
        let mut w = Vec::new();
        if !self.background.trim().is_empty() && parse_hex_colour(&self.background).is_none() {
            w.push(format!("clock.toml: background '{}' is not a hex colour such as \"#1e1e2e\"; \
                            using the default", self.background));
        }
        if !matches!(self.time_format.trim().to_lowercase().as_str(), "" | "12h" | "12hr" | "24h" | "24hr") {
            w.push(format!("clock.toml: time_format '{}' should be \"12h\" or \"24h\"; using 24h",
                           self.time_format));
        }
        if !matches!(self.temperature_unit.trim().to_uppercase().as_str(), "" | "C" | "F") {
            w.push(format!("clock.toml: temperature_unit '{}' should be \"C\" or \"F\"; detecting it instead",
                           self.temperature_unit));
        }
        let font = self.terminal_font.trim().to_lowercase();
        if !(font.is_empty() || font == "auto" || font == "plain" || terminal::FONT_NAMES.contains(&font.as_str())) {
            w.push(format!("clock.toml: unknown terminal_font '{}'; using auto", self.terminal_font));
        }
        w
    }

    /// The `background` setting as RGB, or None when unset or not a hex code.
    fn background_rgb(&self) -> Option<[u8; 3]> {
        parse_hex_colour(&self.background)
    }

    fn time_fmt(&self) -> &str {
        if self.time_format.trim().to_lowercase().starts_with("12") { "%I:%M %p" } else { "%H:%M" }
    }

    fn date_fmt(&self) -> &str {
        if self.date_format.is_empty() { "%A, %-d %B" } else { &self.date_format }
    }

    fn weather_url(&self) -> String {
        let location = self.location.trim();
        if location.is_empty() {
            "https://wttr.in/?format=j1".into()
        } else {
            format!("https://wttr.in/{}?format=j1", encode_location(location))
        }
    }

    /// The name to show under the weather: `location` as typed, when set.
    /// None means show wttr.in's nearest area (the location was guessed from
    /// the IP address, so the user has no name of their own for it).
    fn location_label(&self) -> Option<String> {
        let location = self.location.trim();
        (!location.is_empty()).then(|| location.to_string())
    }

    /// Returns true if Fahrenheit should be used.
    fn use_fahrenheit(&self) -> bool {
        match self.temperature_unit.to_uppercase().as_str() {
            "F" => return true,
            "C" => return false,
            _   => {} // fall through to auto-detect
        }
        // macOS: read system temperature preference
        #[cfg(target_os = "macos")]
        {
            if let Ok(out) = std::process::Command::new("defaults")
                .args(["read", "NSGlobalDomain", "AppleTemperatureUnit"])
                .output()
            {
                let s = String::from_utf8_lossy(&out.stdout);
                if s.trim().eq_ignore_ascii_case("fahrenheit") {
                    return true;
                }
            }
        }
        false
    }
}

/// `location` as it goes in a wttr.in URL. Spaces become `+`, which wttr.in
/// reads as spaces ("Windsor, UK", "New York"); characters that are safe in a
/// URL path stay, including wttr.in's `~` (landmark) and `@` (domain)
/// prefixes; anything else, such as `/`, `?` or the "ã" in "São Paulo", is
/// percent-encoded as UTF-8.
fn encode_location(location: &str) -> String {
    let mut out = String::new();
    for word in location.split_whitespace() {
        if !out.is_empty() { out.push('+'); }
        for b in word.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~,+@".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// A TOML error as one line: what is wrong and on which line of clock.toml.
fn toml_error(content: &str, e: &toml::de::Error) -> String {
    let at = e.span().map(|s| {
        let line = content[..s.start.min(content.len())].matches('\n').count() + 1;
        format!(" on line {line}")
    }).unwrap_or_default();
    format!("clock.toml: {}{at}; using the defaults", e.message().trim().trim_end_matches('.'))
}

/// The known setting a mistyped key was most likely meant to be.
fn closest_key(key: &str) -> Option<&'static str> {
    let key = key.to_lowercase();
    KNOWN_KEYS.iter()
        .map(|&k| (edit_distance(&key, k), k))
        .filter(|&(d, k)| d <= 2.max(k.len() / 3))
        .min()
        .map(|(_, k)| k)
}

/// Levenshtein distance between two strings, counted in chars.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != cb)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

/// Parse "#rrggbb", "rrggbb", "#rgb" or "rgb" (any case) into RGB.
fn parse_hex_colour(s: &str) -> Option<[u8; 3]> {
    let hex = s.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) { return None; }
    let nibble = |i: usize| u8::from_str_radix(&hex[i..i + 1], 16).ok();
    let byte   = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match hex.len() {
        3 => Some([nibble(0)? * 17, nibble(1)? * 17, nibble(2)? * 17]),
        6 => Some([byte(0)?, byte(2)?, byte(4)?]),
        _ => None,
    }
}

// ── Palette (Slate) ───────────────────────────────────────────────────────────

const BG:   [u8; 4] = [15,  23,  42,  255]; // slate-900
const TIME: [u8; 4] = [248, 250, 252, 255]; // slate-50
const DATE: [u8; 4] = [148, 163, 184, 255]; // slate-400
const DIM:  [u8; 4] = [71,  85,  105, 255]; // slate-600
const WARN: [u8; 4] = [251, 191, 36,  255]; // amber-400

// ── Font loading ──────────────────────────────────────────────────────────────

fn load_font(candidates: &[&str]) -> Option<fontdue::Font> {
    for path in candidates {
        if let Ok(data) = std::fs::read(path) {
            if let Ok(font) = fontdue::Font::from_bytes(
                data.as_slice(), fontdue::FontSettings::default()) {
                return Some(font);
            }
        }
    }
    None
}

fn load_system_font() -> Option<fontdue::Font> {
    load_font(&[
        "/System/Library/Fonts/Helvetica.ttc",
        "/Library/Fonts/Arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
    ])
}

/// Bundled Nerd Font for weather icon glyphs (nf-weather, U+E300–U+E3E3), so
/// icons render the same on every platform without a system symbol font.
fn load_symbol_font() -> Option<fontdue::Font> {
    static DATA: &[u8] = include_bytes!("../assets/fonts/HackNerdFontMono-Regular.ttf");
    fontdue::Font::from_bytes(DATA, fontdue::FontSettings::default()).ok()
}

// ── Weather ───────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct WttrRoot {
    current_condition: Vec<Condition>,
    nearest_area:      Vec<Area>,
}

#[derive(Deserialize)]
#[allow(non_snake_case)]
struct Condition {
    temp_C:      String,
    temp_F:      String,
    weatherCode: String,
}

#[derive(Deserialize)]
struct Area {
    #[serde(rename = "areaName")]
    area_name: Vec<Sv>,
}

#[derive(Deserialize)]
struct Sv { value: String }

fn weather_icon(code: &str) -> &'static str {
    match code.parse::<u16>().unwrap_or(0) {
        113                                      => "\u{E30D}", // Sunny
        116                                      => "\u{E302}", // Partly cloudy
        119 | 122                                => "\u{E312}", // Cloudy
        143 | 248 | 260                          => "\u{E313}", // Foggy
        176 | 263 | 266 | 293..=308              => "\u{E318}", // Rainy
        179 | 227 | 230 | 323..=338 | 371 | 395 => "\u{E31A}", // Snowy
        182 | 185 | 281 | 284 | 311..=320        => "\u{E3AD}", // Sleet
        200 | 386..=395                          => "\u{E31D}", // Stormy
        _                                        => "~",
    }
}

#[derive(Clone)]
struct WeatherData {
    icon: &'static str,
    /// Multi-line ASCII picture of the weather, for terminal mode.
    art:  terminal::Art,
    temp: String,
    loc:  String,
}

fn fetch_weather(url: &str, fahrenheit: bool) -> Option<WeatherData> {
    let out = std::process::Command::new("curl")
        .args(["-s", "--max-time", "10", url])
        .output().ok()?;
    if !out.status.success() { return None; }
    let root: WttrRoot = serde_json::from_slice(&out.stdout).ok()?;
    let cond = root.current_condition.into_iter().next()?;
    let area = root.nearest_area.into_iter().next()?;
    let temp = if fahrenheit {
        format!("{}°F", cond.temp_F)
    } else {
        format!("{}°C", cond.temp_C)
    };
    Some(WeatherData {
        icon: weather_icon(&cond.weatherCode),
        art:  terminal::weather_art(cond.weatherCode.parse().unwrap_or(0)),
        temp,
        loc:  area.area_name.into_iter().next().map(|s| s.value).unwrap_or_default(),
    })
}

// ── Canvas ────────────────────────────────────────────────────────────────────

struct Canvas { pixels: Vec<u8>, w: usize, h: usize }

impl Canvas {
    fn new(w: usize, h: usize, bg: [u8; 4]) -> Self {
        let mut pixels = vec![0u8; w * h * 4];
        for px in pixels.chunks_exact_mut(4) { px.copy_from_slice(&bg); }
        Canvas { pixels, w, h }
    }

    fn blend(&mut self, x: usize, y: usize, color: [u8; 4], alpha: f32) {
        if x >= self.w || y >= self.h { return; }
        let i = (y * self.w + x) * 4;
        let ia = 1.0 - alpha;
        for c in 0..3 {
            self.pixels[i + c] =
                (self.pixels[i + c] as f32 * ia + color[c] as f32 * alpha).round() as u8;
        }
        self.pixels[i + 3] = 255;
    }

    fn text(&mut self, font: &fontdue::Font, text: &str,
            size: f32, x: usize, y: usize, color: [u8; 4]) -> usize {
        let mut cx = x;
        for ch in text.chars() {
            let (m, bmp) = font.rasterize(ch, size);
            let gx = cx as isize + m.xmin as isize;
            let gy = y as isize - m.height as isize - m.ymin as isize;
            for (k, &cov) in bmp.iter().enumerate() {
                if cov == 0 { continue; }
                let px = gx + (k % m.width) as isize;
                let py = gy + (k / m.width) as isize;
                if px >= 0 && py >= 0 {
                    self.blend(px as usize, py as usize, color, cov as f32 / 255.0);
                }
            }
            cx += m.advance_width.round() as usize;
        }
        cx
    }

    fn measure(font: &fontdue::Font, text: &str, size: f32) -> usize {
        text.chars().map(|ch| {
            let (m, _) = font.rasterize(ch, size);
            m.advance_width.round() as usize
        }).sum()
    }

    fn text_centered(&mut self, font: &fontdue::Font, text: &str,
                     size: f32, y: usize, color: [u8; 4]) {
        let tw = Self::measure(font, text, size);
        let x  = self.w.saturating_sub(tw) / 2;
        self.text(font, text, size, x, y, color);
    }

    /// Split `text` into lines no wider than the canvas, breaking at spaces.
    fn wrap(font: &fontdue::Font, text: &str, size: f32, max_w: usize) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        for word in text.split_whitespace() {
            let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if cur.is_empty() || Self::measure(font, &next, size) <= max_w {
                cur = next;
            } else {
                lines.push(std::mem::replace(&mut cur, word.to_string()));
            }
        }
        if !cur.is_empty() { lines.push(cur); }
        lines
    }

    fn write_frame(&self, out: &mut impl Write) {
        out.write_all(b"MADO").unwrap();
        out.write_all(&(self.w as u32).to_le_bytes()).unwrap();
        out.write_all(&(self.h as u32).to_le_bytes()).unwrap();
        out.write_all(&self.pixels).unwrap();
        out.flush().unwrap();
    }
}

// ── Resize event ──────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind:   String,
    width:  Option<u32>,
    height: Option<u32>,
}

// ── Mode ──────────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Eq)]
enum Mode { Pixel, Terminal }

/// `--terminal` / `--pixel` win; otherwise terminal mode when stdout is a terminal.
fn pick_mode(args: &[String], stdout_is_tty: bool) -> Mode {
    if args.iter().any(|a| a == "--terminal") { return Mode::Terminal; }
    if args.iter().any(|a| a == "--pixel")    { return Mode::Pixel; }
    if stdout_is_tty { Mode::Terminal } else { Mode::Pixel }
}

fn start_weather(cfg: &ClockConfig) -> Arc<Mutex<Option<WeatherData>>> {
    let weather: Arc<Mutex<Option<WeatherData>>> = Arc::new(Mutex::new(None));
    let shared     = Arc::clone(&weather);
    let url        = cfg.weather_url();
    let label      = cfg.location_label();
    let fahrenheit = cfg.use_fahrenheit();
    std::thread::spawn(move || loop {
        let fresh = fetch_weather(&url, fahrenheit).map(|mut w| {
            // Show the place the user asked for, not wttr.in's nearest
            // district ("Windsor, UK" rather than "Clewer New Town").
            if let Some(label) = &label { w.loc = label.clone(); }
            w
        });
        // Keep the last good reading if a refresh fails.
        if fresh.is_some() { *shared.lock().unwrap() = fresh; }
        std::thread::sleep(Duration::from_secs(600));
    });
    weather
}

// ── Main ──────────────────────────────────────────────────────────────────────

fn main() {
    use std::io::IsTerminal;

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("mado-clock [--terminal | --pixel]\n\n\
                  Without a flag, draws text when stdout is a terminal and\n\
                  pixel frames otherwise. Settings: ~/.config/mado/plugins/clock.toml");
        return;
    }

    let cfg     = ClockConfig::load();
    let weather = start_weather(&cfg);

    match pick_mode(&args, std::io::stdout().is_terminal()) {
        Mode::Terminal => {
            if let Err(e) = terminal::run(&cfg, weather) {
                // A closed pane (EIO / broken pipe) is a normal way to stop.
                if !matches!(e.kind(), std::io::ErrorKind::BrokenPipe) && e.raw_os_error() != Some(5) {
                    eprintln!("mado-clock: {e}");
                    std::process::exit(1);
                }
            }
        }
        Mode::Pixel => run_pixel(&cfg, weather),
    }
}

fn run_pixel(cfg: &ClockConfig, weather: Arc<Mutex<Option<WeatherData>>>) {
    let font = load_system_font().unwrap_or_else(|| {
        eprintln!("mado-clock: no system font found");
        std::process::exit(1);
    });
    let sym_font = load_symbol_font();
    let bg = cfg.background_rgb().map_or(BG, |[r, g, b]| [r, g, b, 255]);

    let dims: Arc<Mutex<(u32, u32)>> = Arc::new(Mutex::new((300, 400)));

    // Stdin event listener
    {
        let dims = Arc::clone(&dims);
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            for line in BufReader::new(stdin.lock()).lines().flatten() {
                if let Ok(ev) = serde_json::from_str::<Event>(&line) {
                    if ev.kind == "resize" {
                        if let (Some(w), Some(h)) = (ev.width, ev.height) {
                            if w > 0 && h > 0 { *dims.lock().unwrap() = (w, h); }
                        }
                    }
                }
            }
        });
    }

    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());

    loop {
        let (w, h) = *dims.lock().unwrap();
        let (w, h) = (w as usize, h as usize);

        let now  = Local::now();
        let time = now.format(cfg.time_fmt()).to_string();
        let date = now.format(cfg.date_fmt()).to_string();

        let time_size  = (w as f32 * 0.18).clamp(22.0, 54.0);
        let sub_size   = (w as f32 * 0.085).clamp(10.0, 18.0);
        let icon_size  = (w as f32 * 0.40).clamp(44.0, 80.0); // Mono Nerd glyphs are narrow

        let mut canvas = Canvas::new(w, h, bg);

        // Time — centred
        let time_y = (h as f32 * 0.32) as usize;
        canvas.text_centered(&font, &time, time_size, time_y, TIME);

        // Date — centred
        let date_y = time_y + (time_size * 1.35) as usize;
        canvas.text_centered(&font, &date, sub_size, date_y, DATE);

        if let Some(ref wx) = *weather.lock().unwrap() {
            // Big icon — centred
            let icon_y = date_y + (sub_size * 1.9 + icon_size * 0.5) as usize;
            if let Some(ref sf) = sym_font {
                canvas.text_centered(sf, wx.icon, icon_size, icon_y, DATE);
            }

            // Temp below icon — centred
            let temp_y = icon_y + (sub_size * 1.5) as usize;
            canvas.text_centered(&font, &wx.temp, sub_size, temp_y, DATE);

            // Location — centred, dimmer
            let loc_y = temp_y + (sub_size * 1.6) as usize;
            canvas.text_centered(&font, &wx.loc, sub_size, loc_y, DIM);
        }

        // clock.toml warnings, wrapped, along the bottom.
        if !cfg.warnings.is_empty() {
            let size   = (sub_size * 0.85).max(10.0);
            let line_h = (size * 1.35) as usize;
            let lines: Vec<String> = cfg.warnings.iter()
                .flat_map(|t| Canvas::wrap(&font, t, size, w.saturating_sub(16)))
                .take((h / 2) / line_h.max(1))
                .collect();
            // Baselines, last line a little above the bottom edge.
            let last = h.saturating_sub((size * 0.6) as usize);
            for (i, l) in lines.iter().enumerate() {
                let y = last.saturating_sub((lines.len() - 1 - i) * line_h);
                canvas.text_centered(&font, l, size, y, WARN);
            }
        }

        canvas.write_frame(&mut out);
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn mode_follows_stdout_without_flags() {
        assert_eq!(pick_mode(&a(&[]), true),  Mode::Terminal);
        assert_eq!(pick_mode(&a(&[]), false), Mode::Pixel);
    }

    #[test]
    fn parses_hex_colours() {
        assert_eq!(parse_hex_colour("#1e1e2e"), Some([0x1e, 0x1e, 0x2e]));
        assert_eq!(parse_hex_colour("1E1E2E"),  Some([0x1e, 0x1e, 0x2e]));
        assert_eq!(parse_hex_colour(" #fff "),  Some([255, 255, 255]));
        assert_eq!(parse_hex_colour("#a0c"),    Some([0xaa, 0x00, 0xcc]));
        assert_eq!(parse_hex_colour("#12345"),  None);
        assert_eq!(parse_hex_colour("#gggggg"), None);
        assert_eq!(parse_hex_colour("red"),     None);
        assert_eq!(parse_hex_colour("#"),       None);
        assert_eq!(parse_hex_colour("#+1+2+3"), None);
    }

    fn url_for(location: &str) -> String {
        ClockConfig { location: location.into(), ..ClockConfig::default() }.weather_url()
    }

    #[test]
    fn spaces_in_location_become_plus() {
        assert_eq!(url_for("Windsor, UK"), "https://wttr.in/Windsor,+UK?format=j1");
        assert_eq!(url_for("New York"),    "https://wttr.in/New+York?format=j1");
        assert_eq!(url_for("  New   York "), "https://wttr.in/New+York?format=j1");
    }

    #[test]
    fn location_keeps_safe_characters() {
        assert_eq!(url_for("Windsor,UK"),     "https://wttr.in/Windsor,UK?format=j1");
        assert_eq!(url_for("New+York"),       "https://wttr.in/New+York?format=j1");
        assert_eq!(url_for("~Eiffel Tower"),  "https://wttr.in/~Eiffel+Tower?format=j1");
        assert_eq!(url_for("LHR"),            "https://wttr.in/LHR?format=j1");
    }

    #[test]
    fn location_encodes_everything_else() {
        assert_eq!(url_for("São Paulo"), "https://wttr.in/S%C3%A3o+Paulo?format=j1");
        assert_eq!(url_for("a/b?c#d"),   "https://wttr.in/a%2Fb%3Fc%23d?format=j1");
    }

    #[test]
    fn empty_location_lets_wttr_guess() {
        assert_eq!(url_for(""),    "https://wttr.in/?format=j1");
        assert_eq!(url_for("   "), "https://wttr.in/?format=j1");
    }

    #[test]
    fn label_is_the_location_as_typed() {
        let c = |l: &str| ClockConfig { location: l.into(), ..ClockConfig::default() }.location_label();
        assert_eq!(c(" Windsor, UK ").as_deref(), Some("Windsor, UK"));
        assert_eq!(c(""), None, "guessed location: show wttr.in's area name");
    }

    #[test]
    fn good_settings_give_no_warnings() {
        let c = ClockConfig::parse("location = \"Heathrow\"\nbackground = \"#1e1e2e\"\n\
                                    temperature_unit = \"C\"\ntime_format = \"24hr\"\n");
        assert!(c.warnings.is_empty(), "{:?}", c.warnings);
        assert_eq!(c.location, "Heathrow");
        assert_eq!(c.time_fmt(), "%H:%M");
    }

    #[test]
    fn missing_file_text_is_quiet() {
        assert!(ClockConfig::parse("").warnings.is_empty());
    }

    #[test]
    fn unknown_key_suggests_the_known_one() {
        let c = ClockConfig::parse("cation = \"Heathrow\"\nbackground = \"#000\"\n");
        assert_eq!(c.warnings, ["clock.toml: unknown setting 'cation', did you mean 'location'?"]);
        assert_eq!(c.background, "#000", "the other settings still apply");
    }

    #[test]
    fn unknown_key_with_no_close_match() {
        let c = ClockConfig::parse("zzz = 1\n");
        assert_eq!(c.warnings, ["clock.toml: unknown setting 'zzz'"]);
    }

    #[test]
    fn syntax_error_names_the_line_and_uses_defaults() {
        let c = ClockConfig::parse("location = \"Heathrow\"\nbackground = #1e1e2e\n");
        assert_eq!(c.warnings.len(), 1);
        assert!(c.warnings[0].contains("line 2") && c.warnings[0].ends_with("using the defaults"),
                "{}", c.warnings[0]);
        assert_eq!(c.location, "");
    }

    #[test]
    fn wrong_type_is_reported() {
        let c = ClockConfig::parse("location = 5\n");
        assert_eq!(c.warnings.len(), 1);
        assert!(c.warnings[0].contains("line 1"), "{}", c.warnings[0]);
    }

    #[test]
    fn bad_values_are_reported() {
        let c = ClockConfig::parse("background = \"red\"\ntime_format = \"13h\"\n\
                                    temperature_unit = \"K\"\nterminal_font = \"comic\"\n");
        assert_eq!(c.warnings.len(), 4, "{:?}", c.warnings);
        assert!(c.background_rgb().is_none());
    }

    #[test]
    fn twelve_hour_spellings() {
        for f in ["12h", "12hr", "12H"] {
            let c = ClockConfig { time_format: f.into(), ..ClockConfig::default() };
            assert_eq!(c.time_fmt(), "%I:%M %p");
        }
    }

    #[test]
    fn flags_override_detection() {
        assert_eq!(pick_mode(&a(&["--terminal"]), false), Mode::Terminal);
        assert_eq!(pick_mode(&a(&["--pixel"]), true),     Mode::Pixel);
    }
}
