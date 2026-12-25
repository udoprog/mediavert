//! A tool to perform batch conversion of books.
//!
//! See [`bookvert`] documentation for more information.
//!
//! [`bookvert`]: https://crates.io/crates/bookvert

use std::process::ExitCode;

use clap::Parser;
use fanfare::{App, Flags};
use terrarium::{Filesystem, Real};

const VERSION: &str = match option_env!("MEDIAVERT_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// A tool to perform batch conversion of books.
#[derive(Parser)]
#[command(author, version, about, max_term_width = 80, version = VERSION)]
struct Opts {
    #[command(flatten)]
    inner: bookvert::cli::Bookvert,
    #[command(flatten)]
    flags: Flags,
}

fn main() -> ExitCode {
    let opts = Opts::parse();
    let app = App::builder("bookvert").flags(opts.flags).start();
    #[allow(
        clippy::disallowed_types,
        reason = "`main` makes the filesystem which is passed down"
    )]
    let fs = Filesystem::from(Real::new());
    app.run(|scope| bookvert::cli::entry(scope, &fs, &opts.inner))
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
