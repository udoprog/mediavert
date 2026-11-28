//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/mediavert-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/mediavert)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/mediavert.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/mediavert)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-mediavert-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/mediavert)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-mediavert-0f766e?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/mediavert/#/manual/)
//!
//! Batch-convert comics, manga, and music libraries without the mess.
//!
//! **mediavert** turns scattered folders and archives (`.zip`, `.cbz`, `.rar`,
//! `.cbr`, `.7z`, `.cb7`) into cleanly named `.cbz` books and tag-organized
//! music collections in a single pass.
//!
//! * **Archives without unpacking.** Read `.zip`, `.rar`, and `.7z` archives
//!   directly in memory—no temporary extraction folders or leftover clutter.
//! * **Safe by default.** Preview every plan with `--dry-run`, detect
//!   destination collisions before work begins, write atomically via `.part`
//!   files, and never overwrite existing files without `--force`.
//! * **Interactive TUI or scripted policies.** Resolve duplicate comic chapters
//!   visually in a terminal UI or automate selection with `--pick` predicates.
//! * **ComicInfo.xml built in.** Embed series, author, artist, publisher,
//!   genre, language, and manga reading direction into generated `.cbz` books.
//! * **Tag-aware music sorting.** Transcode lossless audio (`flac`, `wav`) with
//!   custom bitrates and organize tracks into `Artist/Album (Year)` hierarchies
//!   from embedded tags.
//! * **Non-destructive cleanup.** Hard-link unchanged lossy audio by default
//!   and move processed sources to a clash-free trash directory only after
//!   every task succeeds.
//!
//! It combines two specialized tools as subcommands (also available as
//! standalone binaries):
//!
//! * [`bookvert`] ([git][bookvert-git]) — `mediavert books`: batch-convert
//!   directories and archives of images into `.cbz` books.
//! * [`audiovert`] ([git][audiovert-git]) — `mediavert audio`: batch-convert
//!   and organize tagged or untagged music libraries.
//!
//! **[Read the manual][manual]** for step-by-step guides and examples.
//!
//! <br>
//!
//! ## Getting started
//!
//! Install a prebuilt binary on Linux or macOS (see [Installing
//! mediavert][installing] for Windows, `.rpm`, `.deb`, and Cargo):
//!
//! ```sh
//! curl -fsSL https://udoprog.github.io/mediavert/install.sh | sh
//! ```
//!
//! Or install from crates.io with Cargo:
//!
//! ```sh
//! cargo install --locked mediavert
//! ```
//!
//! <br>
//!
//! ## Examples
//!
//! Try `mediavert audio` on the bundled example. The `unsorted` directory holds
//! one album both as a folder and as an archive, so `--keep-going` reports the
//! duplicate as a collision and converts the rest:
//!
//! ```sh
//! mediavert audio --meta -D -k examples/unsorted --to examples/sorted
//! ```
//!
//! Or preview `mediavert books` on the bundled comic chapters:
//!
//! ```sh
//! mediavert books --dry-run --out /tmp/out "examples/That time I sorted books"
//! ```
//!
//! [`bookvert`]: https://crates.io/crates/bookvert
//! [bookvert-git]: https://github.com/udoprog/mediavert/tree/main/crates/bookvert
//! [`audiovert`]: https://crates.io/crates/audiovert
//! [audiovert-git]: https://github.com/udoprog/mediavert/tree/main/crates/audiovert
//! [manual]: https://udoprog.github.io/mediavert/#/manual/
//! [installing]: https://udoprog.github.io/mediavert/#/manual/installing

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Subcommand)]
enum Command {
    Books(bookvert::cli::Bookvert),
    Audio(audiovert::cli::Audiovert),
}

const VERSION: &str = match option_env!("MEDIAVERT_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// A tool to perform batch conversion of media.
#[derive(Parser)]
#[command(author, about, max_term_width = 80, version = VERSION)]
struct Opts {
    #[command(subcommand)]
    command: Command,
}

fn main() -> Result<()> {
    let opts = Opts::parse();

    match opts.command {
        Command::Books(opts) => bookvert::cli::entry(&opts),
        Command::Audio(opts) => audiovert::cli::entry(&opts),
    }
}
