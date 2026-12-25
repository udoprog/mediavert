//! A tool to perform batch conversion of audio.
//!
//! See [`audiovert`] documentation for more information.
//!
//! [`audiovert`]: https://crates.io/crates/audiovert

use std::process::ExitCode;

use clap::Parser;
use fanfare::{App, Flags};
use terrarium::{Filesystem, Real};

const VERSION: &str = match option_env!("MEDIAVERT_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// A tool to perform batch conversion of audio.
#[derive(Parser)]
#[command(author, version, about, max_term_width = 80, version = VERSION)]
pub struct Opts {
    #[command(flatten)]
    inner: audiovert::cli::Audiovert,
    #[command(flatten)]
    flags: Flags,
}

fn main() -> ExitCode {
    let opts = Opts::parse();
    let mut flags = opts.flags;
    flags.verbose |= opts.inner.is_dry_run();
    let app = App::builder("audiovert").flags(flags).start();
    #[allow(
        clippy::disallowed_types,
        reason = "`main` makes the filesystem which is passed down"
    )]
    let fs = Filesystem::from(Real::new());
    app.run(|scope| audiovert::cli::entry(scope, &fs, &opts.inner))
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::Opts;

    #[test]
    fn arguments() {
        Opts::command().debug_assert();
    }
}
