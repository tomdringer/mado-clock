# mado-clock

A clock, date and weather plugin for [Mado](https://github.com/tomdringer/mado).
It runs in two ways:

- **Pixel mode:** a native panel, drawn with your system font.
- **Terminal mode:** text in a terminal pane, with the time in large ASCII
  digits and a coloured picture of the weather.

Weather comes from [wttr.in](https://wttr.in) and refreshes every 10 minutes.

## Install

```sh
mado plugin install clock                  # pixel mode (the default)
mado plugin install clock --kind terminal  # terminal mode
```

This adds an entry like this to Mado's `~/.config/mado/config.toml`:

```toml
[[plugins]]
id       = "clock"
command  = "/home/you/.config/mado/plugins/clock"
kind     = "terminal"   # or "pixel"
```

To switch mode later, change `kind` and restart Mado.

## Settings

Settings live in `~/.config/mado/plugins/clock.toml`. Every setting is
optional; leave the file out to use the defaults. Restart Mado after changing
it.

```toml
location         = "London"
time_format      = "24h"
date_format      = "%A, %-d %B"
temperature_unit = "C"
terminal_font    = "auto"
background       = "#1e1e2e"
```

| Setting | Values | Default | Mode |
|---|---|---|---|
| `location` | A town, city or airport code, e.g. `"London"`, `"Windsor,UK"`, `"LHR"`. Use `+` for spaces: `"New+York"` | Guessed from your IP address | Both |
| `time_format` | `"24h"` or `"12h"` (`"24hr"` and `"12hr"` work too) | `"24h"` | Both |
| `date_format` | A [strftime](https://docs.rs/chrono/latest/chrono/format/strftime/index.html) pattern, e.g. `"%a %-d %b %Y"` | `"%A, %-d %B"` (Monday, 21 December) | Both |
| `temperature_unit` | `"C"` or `"F"` | macOS: your system setting. Elsewhere: `"C"` | Both |
| `terminal_font` | See [Fonts](#fonts) | `"auto"` | Terminal |
| `background` | A hex colour: `"#1e1e2e"`, `"1e1e2e"`, `"#123"` | Pixel: dark slate. Terminal: the pane's own background | Both |

### Location

If `location` is empty, wttr.in guesses where you are from your IP address.
On a VPN, a proxy or mobile data that guess can be a long way off, so set it.

Write spaces as `+`. `"New York"` gets no weather at all, and `"New_York"`
finds somewhere else entirely.

Add the country when a name is shared: `"Windsor"` is Windsor, Ontario, so use
`"Windsor,UK"`. The name the clock shows is wttr.in's nearest named area, so it
can be a district rather than the town you typed (`"Windsor,UK"` shows as
Clewer New Town).

### Fonts

`terminal_font` picks how the time is drawn in terminal mode:

| Value | What you get |
|---|---|
| `"auto"` | The biggest that fits the pane, trying `mono9`, then `standard`, then `future` |
| `"standard"`, `"small"`, `"big"`, `"slant"` | FIGlet fonts |
| `"mono12"`, `"mono9"`, `"smblock"`, `"future"`, `"wideterm"` | Toilet fonts |
| `"plain"` | Normal-sized text, no large digits |

If the font you choose doesn't fit the pane, the time is shown as plain text
instead. The bigger fonts need a lot of room: `mono12` needs a pane about 50
columns wide, so make the pane bigger if you only see plain text.

### Weather picture

In terminal mode the weather is a five-line coloured picture with the
temperature underneath. The picture is only drawn when it fits below the large
digits; on a short or narrow pane you get a one-line icon instead, so the time
stays large. Pictures are from [wego](https://github.com/schachmat/wego), the
art wttr.in uses (ISC licence, see `LICENSE-wego`).

### Mistakes in clock.toml

Problems in `clock.toml` are shown in amber at the bottom of the clock, for
example:

- an unknown setting, with the one you probably meant:
  `unknown setting 'cation', did you mean 'location'?` The other settings still
  apply.
- a file that isn't valid TOML, or a value of the wrong type, with its line
  number. The clock then uses its defaults.
- a value the clock doesn't understand, such as `background = "red"`.

## Running it on its own

```sh
mado-clock              # terminal mode in a terminal, pixel mode in a pipe
mado-clock --terminal   # force terminal mode
mado-clock --pixel      # force pixel mode
```

Ctrl+C or Ctrl+D quits terminal mode.

## Building

```sh
cargo build --release
cargo test
```
