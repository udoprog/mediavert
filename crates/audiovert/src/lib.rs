//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/mediavert-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/mediavert)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/audiovert.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/audiovert)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-audiovert-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/audiovert)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-mediavert-0f766e?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/mediavert/#/manual/)
//!
//! Batch-convert lossless music, process zipped or rared albums in memory, and
//! organize your library from embedded tags—safely and non-destructively.
//!
//! `audiovert` (also available as `mediavert audio`) recursively scans
//! directories and `.zip`, `.rar`, and `.7z` archives for audio files (`flac`,
//! `wav`, `mp3`, `ogg`, `aac`). Hidden files are skipped, `.gitignore` and
//! `.ignore` files are not applied, and extensions are matched
//! case-insensitively.
//!
//! Install a prebuilt binary (includes `mediavert`, `bookvert`, and
//! `audiovert`):
//!
//! ```sh
//! curl -fsSL https://udoprog.github.io/mediavert/install.sh | sh
//! ```
//!
//! Or install with Cargo:
//!
//! ```sh
//! cargo install --locked audiovert
//! ```
//!
//! **[Read the audio guide][manual]** for custom conversion rules, bitrate
//! tuning, and safe trashing.
//!
//! <br>
//!
//! ## How it works
//!
//! By default, lossless formats are converted to `mp3` at `320kbps` (via
//! `ffmpeg`), and lossy files are hard-linked to the target directory (files
//! from archives are copied, and `--move` moves files instead). Custom `-c`
//! conversion rules and `--bitrates` let you target any combination of formats.
//!
//! Unless `--to <dir>` is specified, conversions are performed in place. Source
//! files are never removed unless `--trash-source` is specified, which moves
//! them to the trash directory (`--trash`, defaulting to `~/trash` or
//! `~/Trash`) once all tasks reading them have succeeded. Names in the trash
//! are never overwritten—a clash gives `name (1).ext`—and directories emptied
//! by trashing below a searched path are removed automatically. Sources inside
//! archives and files moved with `--move` are not trashed.
//!
//! Two conversions that would write the same output path are caught as an
//! error, and an existing destination is left alone unless `--force` is
//! specified. Errors abort the run unless `--keep-going` is specified, and if
//! any task fails the exit status is non-zero.
//!
//! Archives (`.zip`, `.rar`, `.7z`) are extracted in memory and treated as
//! folders named after the archive:
//!
//! ```text
//! input/
//!   # music.zip (archive)
//!   music/
//!     song1.flac
//!     song2.flac
//! ```
//!
//! With `--meta`, output paths are built from embedded tags instead of
//! mirroring the input path:
//!
//! ```text
//! {Artist}/{Album} ({Year})/[{Media} {Disc:02}/]{Artist} - {Album} - {Track:02} - {Title}.{ext}
//! ```
//!
//! The disc directory is only used when the disc total is greater than one. A
//! file missing any of the year, album, artist, title, or track number tags is
//! reported as an error and skipped, and the run continues anyway with
//! `--keep-going`. Without `--to` the paths are built inside of the searched
//! directory.
//!
//! <br>
//!
//! ## Usage
//!
//! Preview what `audiovert` will do with `--dry-run` (`-D`) first:
//!
//! ```sh
//! audiovert --dry-run --to sorted unsorted
//! ```
//!
//! Once the plan looks good, run it without `--dry-run`. Pass `--trash` to
//! choose where trashed files go when using `--trash-source`:
//!
//! ```sh
//! audiovert --to sorted --trash trash unsorted
//! ```
//!
//! The same is available as `mediavert audio`. To sort the bundled examples by
//! their tags, skipping files without the required ones:
//!
//! ```sh
//! mediavert audio --meta -D -k examples/unsorted --to examples/sorted
//! ```
//!
//! [manual]: https://udoprog.github.io/mediavert/#/manual/audio

#![allow(clippy::drain_collect)]

mod bitrates;
pub mod cli;
mod condition;
mod config;
mod format;
mod link;
mod meta;
mod out;
mod set_bit_rate;
mod shell;
mod tasks;
