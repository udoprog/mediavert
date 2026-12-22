//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/mediavert-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/mediavert)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/audiovert.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/audiovert)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-audiovert-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/audiovert)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-audiovert-b7410e?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/mediavert/#/manual/)
//!
//! Convert lossless music, read zipped or rared albums in memory, and
//! optionally organize your music library from embedded audio tags.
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
//! By default, lossless formats (`flac`, `wav`) are converted via `ffmpeg` to
//! `mp3` at `320 kbps`, and lossy files (`mp3`, `ogg`, `aac`) are hard-linked
//! into the destination directory so they do not duplicate disk space, or copied if
//! that is on another filesystem or on one without hard links (files read from
//! archives are always copied, and `--move` moves regular files instead, once any
//! conversion of them has succeeded). Custom `-c` / `--conversion` rules and
//! `--bitrates` let you target any combination of formats.
//!
//! Unless `--to <dir>` is specified, conversions happen in place inside the
//! searched folder. Existing destination files are skipped unless `--force` is
//! set, and two inputs that would write to the same destination path are caught
//! as a collision error before work starts. Errors, such as a broken archive or a
//! directory which can't be read, abort the run unless `--keep-going` is passed to
//! skip them, and if any task fails the exit status is non-zero.
//!
//! If the output or the trash directory is below a searched folder it is left out,
//! so that running the same command again doesn't pick up what is already there.
//! Give it, or a folder inside of it, as a path to search it anyway.
//!
//! Source files are never deleted. With `--trash-source`, sources are moved to
//! the trash directory (`--trash`, defaulting to `~/trash`, or `~/Trash` if it
//! exists) only after every task reading them has succeeded. Existing files in
//! the trash are never overwritten (conflicts become `name (1).ext`), and
//! folders below a searched path left empty by trashing are removed
//! automatically. Files inside archives and files moved with `--move` are not
//! trashed.
//!
//! Archives (`.zip`, `.rar`, `.7z`) are read in memory and treated like folders
//! named after the archive:
//!
//! ```text
//! input/
//!   # music.zip (archive)
//!   music/
//!     song1.flac
//!     song2.flac
//! ```
//!
//! With `--meta`, output paths are built from embedded audio tags instead of
//! mirroring the input folder layout:
//!
//! ```text
//! {Artist}/{Album} ({Year})/[{Media} {Disc:02}/]{Artist} - {Album} - {Track:02} - {Title}.{ext}
//! ```
//!
//! The disc subfolder is added only when the tags indicate more than one disc.
//! A track missing any required tag (year, album, artist, title, or track
//! number) is reported as an error, which aborts the run, or is skipped with
//! `--keep-going`. Without `--to`, tag-based folders are created inside the
//! searched directory.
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
//! Once the plan looks right, run it without `--dry-run`. Pass `--trash` to
//! choose where trashed files go when using `--trash-source`:
//!
//! ```sh
//! audiovert --to sorted --trash trash unsorted
//! ```
//!
//! The same is available as `mediavert audio`. Try it on the bundled example
//! (which holds one album both as a folder and inside a `.7z` archive, so `-k`
//! reports the collision and previews the rest):
//!
//! ```sh
//! mediavert audio --meta -D -k examples/unsorted --to examples/sorted
//! ```
//!
//! [manual]: https://udoprog.github.io/mediavert/#/manual/audio

// `clippy.toml` can exempt tests from the other lints, but not from these.
#![cfg_attr(test, allow(clippy::arithmetic_side_effects, clippy::string_slice))]

mod bitrates;
pub mod cli;
mod condition;
mod config;
mod error;
pub use self::error::Error;
mod format;
mod meta;
mod set_bit_rate;
mod shell;
mod tasks;
