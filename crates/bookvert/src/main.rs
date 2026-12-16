//! A tool to perform batch conversion of books.
//!
//! See [`bookvert`] documentation for more information.
//!
//! [`bookvert`]: https://crates.io/crates/bookvert

use std::process::ExitCode;

use clap::Parser;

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
}

fn main() -> ExitCode {
    let opts = Opts::parse();

    match bookvert::cli::entry(&opts.inner) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", error.report());
            ExitCode::FAILURE
        }
    }
}
