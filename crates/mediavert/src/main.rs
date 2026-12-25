//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/mediavert-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/mediavert)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/mediavert.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/mediavert)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-mediavert-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/mediavert)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-mediavert-b7410e?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/mediavert/#/manual/)
//!
//! Batch-convert comic books and music libraries from folders and archives.
//!
//! **mediavert** is a command-line tool for organizing media stored across
//! folders and `.zip`, `.rar`, or `.7z` archives. It bundles two subcommands
//! (also installed as standalone binaries):
//!
//! * [`bookvert`] ([git][bookvert-git]) — `mediavert books`: package folders
//!   and archives of comic or manga images into numbered `.cbz` comic-book
//!   archives with `ComicInfo.xml` metadata.
//! * [`audiovert`] ([git][audiovert-git]) — `mediavert audio`: convert lossless
//!   music with `ffmpeg` and optionally organize tracks by their embedded tags.
//!
//! * **Reads archives directly.** Reads `.zip`, `.rar`, and `.7z` archives (as
//!   well as comic archives `.cbz`, `.cbr`, and `.cb7`) in memory without
//!   unpacking them into temporary folders first.
//! * **Safe by default.** Preview changes with `--dry-run`, catch destination
//!   collisions before writing, leave existing files alone unless `--force` is
//!   set, and write outputs through temporary `.part` files so interrupted runs
//!   leave no half-written files behind.
//! * **Interactive or scripted book selection.** Review detected volumes and
//!   choose between duplicate releases in an interactive terminal picker, or
//!   automate selection with `--pick` rules.
//! * **Comic metadata built in.** Writes a `ComicInfo.xml` metadata file into
//!   every `.cbz` archive—with series, volume number, and page count, plus
//!   optional author, artist, publisher, genre, language, and manga reading
//!   direction.
//! * **Audio conversion and tag sorting.** Converts lossless FLAC and WAV files
//!   using `ffmpeg` (to 320 kbps MP3 by default, or OGG and AAC with custom
//!   bitrates), and optionally sorts tracks into `Artist/Album (Year)` folders
//!   with `--meta`.
//! * **Careful file handling.** Hard-links unchanged lossy tracks by default to
//!   avoid duplicating disk space, or copies them to another filesystem. With
//!   `--trash-source`, source files are moved to a trash folder (never
//!   overwriting existing files) only after every task using them succeeds.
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

use std::error::Error;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fanfare::{App, Flags};
use terrarium::{Filesystem, Real};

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
    #[command(flatten)]
    flags: Flags,
}

fn main() -> ExitCode {
    let opts = Opts::parse();
    let mut flags = opts.flags;

    if let Command::Audio(audio) = &opts.command {
        flags.verbose |= audio.is_dry_run();
    }

    let app = App::builder("mediavert").flags(flags).start();
    #[allow(
        clippy::disallowed_types,
        reason = "`main` makes the filesystem which is passed down"
    )]
    let fs = Filesystem::from(Real::new());

    app.run(|scope| match &opts.command {
        Command::Books(books) => {
            bookvert::cli::entry(scope, &fs, books).map_err(Box::<dyn Error>::from)
        }
        Command::Audio(audio) => {
            audiovert::cli::entry(scope, &fs, audio).map_err(Box::<dyn Error>::from)
        }
    })
}

#[cfg(test)]
mod tests {
    use clap::{CommandFactory, Parser};

    use super::{Command, Opts};

    #[test]
    fn arguments() {
        Opts::command().debug_assert();
    }

    #[test]
    fn verbose_is_global_for_books() {
        let opts = Opts::try_parse_from(["mediavert", "books", "-v", "path"]).unwrap();
        assert!(opts.flags.verbose);
        assert!(matches!(opts.command, Command::Books(..)));
    }

    #[test]
    fn verbose_is_global_for_audio() {
        let opts = Opts::try_parse_from(["mediavert", "audio", "-v", "path"]).unwrap();
        assert!(opts.flags.verbose);
        assert!(matches!(opts.command, Command::Audio(..)));
    }
}
