//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/mediavert-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/mediavert)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/bookvert.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/bookvert)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-bookvert-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/bookvert)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-bookvert-b7410e?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/mediavert/#/manual/)
//!
//! Package loose folders and archives of comic or manga page images into
//! consistently numbered `.cbz` comic-book archives with `ComicInfo.xml`
//! reader metadata.
//!
//! `bookvert` (also available as `mediavert books`) scans directories and
//! `.zip`, `.cbz`, `.rar`, `.cbr`, `.7z`, and `.cb7` archives in memory for
//! image files, groups them by volume number, lets you choose which copy to
//! keep in an interactive terminal picker (or with `--pick` rules), and writes
//! `.cbz` archives with no external runtime dependencies.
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
//! Point `bookvert` at folders or archives containing image files. Pages are
//! ordered by filename, with numbers compared by value so that `2.jpg` comes
//! before `10.jpg`:
//!
//! * `That time I sorted books/Chapter 1/`
//! * `That time I sorted books/Chapter 1 fix/`
//! * `That time I sorted books/Chapter 2/`
//!
//! > Try a dry run on the bundled [`examples` directory][examples]:
//! >
//! > ```sh
//! > cargo run -p bookvert -- --dry-run --out /tmp/out "examples/That time I sorted books"
//! > ```
//!
//! Without a path, the current directory is scanned. An input which can't be read,
//! such as a broken archive, is reported and skipped, and the run ends with an
//! error once the other volumes are written. Symlinks to files are followed, but
//! symlinks to directories are only if they are given as a path.
//!
//! The same command can be run again. A directory given with `--out` which is below
//! a scanned one is left out, unless it is given as a path itself. Where the output
//! is written to a directory which is scanned, a `.cbz` which is about to be written
//! is not used as a source, and is left as it is if it is all there is of its
//! volume.
//!
//! Each book gets a volume number from its folder name (or archive name, when
//! an archive holds a single folder or pages at the archive root): the number
//! after the first volume or chapter keyword (`vol`, `volume`, `v`, `ch`,
//! `chapter`, or `#`, as in `Vol 5`, `v2`, or `#3`), falling back to the last
//! number in the name. A warning names the chosen number whenever a name
//! contains more than one.
//!
//! By default (unless `--non-interactive` / `-n` is passed), `bookvert` opens
//! an interactive terminal picker before writing anything so you can review
//! volumes, set the series name, and compare page counts and file sizes when
//! multiple sources match the same volume:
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
//! ## Scripted selection with `--pick`
//!
//! For unattended runs, pass `--pick` / `-p` to choose among duplicates
//! automatically, together with `--non-interactive` / `-n` to stop with an
//! error if the series name is missing or any volume choice remains unresolved.
//!
//! > For the full flag reference, see `--help`.
//!
//! Format: `[from=]to`, with multiple rules separated by commas. Rules with a
//! `from` selector are checked before catch-all rules.
//!
//! * **`from`**: a volume number, a range (`n..m` exclusive, `n..=m`
//!   inclusive, `n..`, `..m`, `..=m`, or `..`), or a `/regex/` matching
//!   candidate names.
//! * **`to`**: `first`, `last`, `most-pages`, `largest`, `smallest`, a
//!   zero-based index, or a regular expression picking the first matching
//!   candidate (wrap in `/regex/` if it contains `,` or `=`).
//!
//! A candidate's name is its folder relative to the given path, or the folder's
//! own name if it was given directly. In an archive it is the archive's name
//! without its extension, followed by `/folder` for pages in a folder inside of
//! it. `--include` and `--exclude` match the same names.
//!
//! Examples:
//! - `-p most-pages` picks the match with the most pages for all volumes.
//! - `-p 3=first` picks the first match for volume 3.
//! - `-p 3=1` picks the second match for volume 3.
//! - `-p 1..=5=most-pages` picks the match with the most pages for volumes 1
//!   through 5.
//! - `-p fix` or `-p /fix/` picks the first match whose name contains `fix`.
//! - `-p /fix/=last` picks the last match whose name contains `fix`.
//!
//! [examples]: https://github.com/udoprog/mediavert/tree/main/examples
//! [manual]: https://udoprog.github.io/mediavert/#/manual/books

// `clippy.toml` can exempt tests from the other lints, but not from these.
#![cfg_attr(test, allow(clippy::arithmetic_side_effects, clippy::string_slice))]

mod interactive;
use self::interactive::App;

mod state;
use self::state::{Book, Page, State, Volume};

pub mod cli;
mod error;
pub use self::error::Error;
mod styles;
