# Changelog

All notable changes to mado-clock are documented here.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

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

[0.2.8]: https://github.com/tomdringer/mado-clock/compare/v0.2.7...v0.2.8
[0.2.7]: https://github.com/tomdringer/mado-clock/compare/v0.2.6...v0.2.7
[0.2.6]: https://github.com/tomdringer/mado-clock/compare/v0.2.5...v0.2.6
