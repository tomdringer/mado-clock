# Vendored figlet-rs 1.0.0

This is [figlet-rs](https://github.com/yuanbohan/rs-figlet) 1.0.0, copied from
crates.io unchanged except for one line in `Cargo.toml`: it depends on
`zip = "9.7.1"` instead of `zip = "0.6"`.

**Why:** zip 0.6 has known vulnerabilities, and figlet-rs 1.0.0 (the latest
release) pins it, so mado-clock could not update zip on its own. The issue is
raised upstream but not yet fixed. figlet-rs only uses zip to unpack its own
built-in Toilet fonts, and its API use (`ZipArchive::new`, `by_index`) works
unchanged with zip 9.

**Remove this folder** (and the `[patch.crates-io]` entry in mado-clock's
`Cargo.toml`) once a figlet-rs release depends on a fixed zip.

Licence: Apache-2.0, see `LICENSE-APACHE` and `COPYRIGHT`.
