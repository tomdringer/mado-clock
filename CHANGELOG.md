# Changelog

All notable changes to mado-clock are documented here.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.2.10] - 2026-12-21

### Added
- A README listing every `clock.toml` setting

### Fixed
- A `location` with spaces gets weather: `"Windsor, UK"` and `"New York"`
  used to get none, because the space broke the request. Spaces are sent as
  `+`, and other characters are encoded, so `"São Paulo"` works too
- The clock shows your `location` as you wrote it, instead of wttr.in's
  nearest district (`"Windsor, UK"` showed as Clewer New Town). With no
  `location`, it still shows the area wttr.in found

### Security
- `zip` updated from 0.6.6, which has known vulnerabilities, to 9.10.0.
  figlet-rs 1.0.0 (the latest release) pins zip 0.6, so mado-clock now
  builds a vendored copy of figlet-rs that depends on zip 9.7.1 or later
  (`vendor/figlet-rs`, see `VENDORED.md` there). zip was only ever used to
  unpack figlet-rs's own built-in fonts

## [0.2.9] - 2026-12-20

### Added
- Warnings for problems in `clock.toml`, shown in amber at the bottom of the
  pane in both modes and printed to stderr:
  - an unknown setting, with the setting it was probably meant to be
    (`unknown setting 'cation', did you mean 'location'?`); the other
    settings still apply
  - a file that isn't valid TOML, or a value of the wrong type, with the line
    number; the clock then uses its defaults, as before
  - a value the clock doesn't understand for `background`, `time_format`,
    `temperature_unit` or `terminal_font`

### Fixed
- `time_format = "12hr"` now gives the 12-hour clock (only `"12h"` did);
  `"24hr"` is accepted for the 24-hour clock without a warning

## [0.2.8] - 2026-12-20

### Added
- `background` setting in `~/.config/mado/plugins/clock.toml`: a hex colour
  such as `"#1e1e2e"` (`"1e1e2e"`, `"#123"` and `"123"` work too) sets the
  clock's background in both modes. In terminal mode every cell is painted
  with it; left out, the pane's own background shows as before. A value that
  is not a hex code prints a warning and the default is used

## [0.2.7] - 2026-12-20

### Added
- Terminal mode draws a five-line, coloured ASCII picture of the weather above
  the temperature, in place of the Nerd Font glyph. The pictures are from
  [wego](https://github.com/schachmat/wego), the art wttr.in uses (ISC
  licence, see `LICENSE-wego`). On a pane too short or narrow for the picture
  and big digits together, the one-line glyph comes back so the time stays
  large

## [0.2.6] - 2026-12-20

### Added
- Terminal mode alongside pixel mode: large figlet digits for the time, with
  the date and weather below. The mode follows stdout (a terminal means
  terminal mode, a pipe means pixel mode); `--terminal` or `--pixel`
  overrides it. `terminal_font` in `clock.toml` picks the font
- `mado-plugin.json` declares both kinds: `"kinds": ["pixel", "terminal"]`,
  with pixel as the default

### Security
- Each release publishes SHA256 checksums alongside the binaries

[0.2.10]: https://github.com/tomdringer/mado-clock/compare/v0.2.9...v0.2.10
[0.2.9]: https://github.com/tomdringer/mado-clock/compare/v0.2.8...v0.2.9
[0.2.8]: https://github.com/tomdringer/mado-clock/compare/v0.2.7...v0.2.8
[0.2.7]: https://github.com/tomdringer/mado-clock/compare/v0.2.6...v0.2.7
[0.2.6]: https://github.com/tomdringer/mado-clock/compare/v0.2.5...v0.2.6
