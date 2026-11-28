//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/mediavert-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/mediavert)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/bookvert.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/bookvert)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-bookvert-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/bookvert)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-mediavert-0f766e?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/mediavert/#/manual/)
//!
//! Turn loose folders and mixed archives of comic and manga pages into cleanly
//! numbered `.cbz` volumes with optional `ComicInfo.xml` metadata.
//!
//! `bookvert` (also available as `mediavert books`) scans directories and
//! `.zip`, `.cbz`, `.rar`, `.cbr`, `.7z`, and `.cb7` archives for image files,
//! groups them into volumes automatically, resolves duplicates via an
//! interactive terminal UI or scripted `--pick` policies, and writes
//! ready-to-read `.cbz` files—with zero external runtime dependencies.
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
//! cargo install --locked bookvert
//! ```
//!
//! **[Read the books guide][manual]** for full documentation and
//! `ComicInfo.xml` metadata options.
//!
//! <br>
//!
//! ## Usage
//!
//! Point `bookvert` at a group of semi-structured directories or archives
//! containing lexically sorted image files:
//!
//! * `That time I sorted books/Chapter 1/`
//! * `That time I sorted books/Chapter 1 fix/`
//! * `That time I sorted books/Chapter 2/`
//!
//! > Try it on the bundled [`examples` directory][examples]:
//! >
//! > ```sh
//! > cargo run -p bookvert -- --dry-run --out /tmp/out "examples/That time I sorted books"
//! > ```
//!
//! Each book is assigned a volume number from its folder name (or archive name,
//! for an archive holding a single folder or pages at the archive root): the
//! number after the first volume or chapter keyword (`vol`, `volume`, `v`,
//! `ch`, `chapter`, or `#`, as in `Vol 5`, `v2`, or `#3`), else the last number
//! in the name. A warning names the chosen number whenever a name contains more
//! than one.
//!
//! When multiple sources map to the same volume, `bookvert` launches an
//! interactive TUI so you can compare page counts and sizes and choose which
//! one to keep:
//!
//! ![volumes](https://raw.githubusercontent.com/udoprog/mediavert/main/doc/showcase.png)
//! ![select a book](https://raw.githubusercontent.com/udoprog/mediavert/main/doc/showcase2.png)
//!
//! Once confirmed with the name `That time I sorted books`, `bookvert` writes
//! `That time I sorted books 001.cbz` and `That time I sorted books 002.cbz` in
//! the output directory.
//!
//! <br>
//!
//! ## Policies
//!
//! For unattended runs, set a pick policy with `--pick` / `-p` (and
//! `--non-interactive` / `-n` to error if any ambiguity remains).
//!
//! > For the most up-to-date information, see `--help`.
//!
//! <br>
//!
//! #### Pick books with `--pick`
//!
//! Format: `[from=]to`, where several predicates can be separated by commas.
//! Predicates with a `from` are tried before those without.
//!
//! The `from` is a book number, a range, or a `/regex/`. A range is `n..m`
//! (exclusive), `n..=m` (inclusive), `n..` (open-ended), `..m`, `..=m`, or `..`
//! (all), and must be followed by `=to`. With a `/regex/`, `to` picks among the
//! books whose title matches it.
//!
//! The `to` target can be `first`, `last`, `most-pages`, `largest`, `smallest`,
//! a zero-based index, or a regular expression picking the first book whose
//! title matches. Write a regular expression as `/regex/` if it contains `,` or
//! `=`.
//!
//! Examples:
//! - `-p most-pages` picks the match with the most pages for all books.
//! - `-p 3=first` picks the first match for book number 3.
//! - `-p 3=1` picks the second match for book number 3.
//! - `-p 1..=5=most-pages` picks the match with the most pages for books 1
//!   through 5.
//! - `-p fix` or `-p /fix/` picks the first book whose title contains `fix`.
//! - `-p /fix/=last` picks the last book whose title contains `fix`.
//!
//! [examples]: https://github.com/udoprog/mediavert/tree/main/examples
//! [manual]: https://udoprog.github.io/mediavert/#/manual/books

mod interactive;
use self::interactive::App;

mod state;
use self::state::{Book, Page, State, Volume};

pub mod cli;
mod styles;
