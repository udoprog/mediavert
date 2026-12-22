use core::fmt;

use std::io;
use std::num::ParseIntError;
use std::path::PathBuf;

pub(crate) use because::Context;

pub(crate) type Result<T, E = Error> = core::result::Result<T, E>;

/// Error raised by `bookvert`.
#[derive(because::Error)]
pub struct Error {
    #[error(boxed)]
    message: Box<Message>,
    source: Option<Box<Source>>,
}

#[derive(because::Message)]
pub(crate) enum Message {
    #[message("Invalid manga value '{0}'")]
    InvalidManga(String),
    #[message("Missing pick target")]
    MissingPickTarget,
    #[message("Parsing regex '{0}'")]
    ParsingRegex(String),
    #[message("Parsing number '{0}'")]
    ParsingNumber(String),
    #[message("Parsing '{0}'")]
    ParsingPredicate(String),
    #[message("Parsing pick predicate '{0}'")]
    ParsingPickPredicate(String),
    #[message("Empty pick predicate")]
    EmptyPickPredicate,
    #[message("Missing closing '/' in regex")]
    MissingRegexEnd,
    #[message("Expected '=' after regex, found '{0}'")]
    ExpectedEquals(String),
    #[message("Range '{0}' has no target, use something like '{0}=first'")]
    RangeWithoutTarget(String),
    #[message("Reading metadata of {0}")]
    ReadingMetadata(PathBuf),
    #[message("Opening {0}")]
    Opening(PathBuf),
    #[message("Reading pages from {0}")]
    ReadingPages(PathBuf),
    #[message("Opening the interactive picker, use `--non-interactive` to run without a terminal")]
    OpeningTerminal,
    #[message("Drawing terminal")]
    DrawingTerminal,
    #[message("Reading terminal event")]
    ReadingTerminalEvent,
    #[message("Aborting due to non-interactive errors.")]
    NonInteractiveErrors,
    #[message("Aborting due to user cancellation.")]
    UserCancelled,
    #[message("No name specified for volume")]
    MissingVolumeName,
    #[message("ComicInfo.xml generation")]
    ComicInfo,
    #[message("Failed to create parent directory {0}")]
    CreatingParentDir(PathBuf),
    #[message("Failed to create file {0}")]
    CreatingFile(PathBuf),
    #[message("Failed to write file {0}")]
    WritingFile(PathBuf),
    #[message("Failed to rename {from} to {to}")]
    Renaming { from: PathBuf, to: PathBuf },
    #[message("Refusing to write {name} outside of {out}")]
    OutsideOutput { name: String, out: PathBuf },
    #[message("Refusing to read {path}, which volume {number} replaces")]
    SourceIsOutput { path: PathBuf, number: u32 },
    #[message("Pages missing from the source ({0})")]
    MissingPages(usize),
    #[message("Interrupted")]
    Interrupted,
    #[message("{0}")]
    Failures(String),
    #[message("Writing {0} to the archive")]
    WritingEntry(&'static str),
    #[message("Finishing the archive")]
    FinishingArchive,
    #[message("Error while reading book pages")]
    ReadingBookPages,
}

#[derive(Debug, because::Source)]
enum Source {
    Io(io::Error),
    Fmt(fmt::Error),
    Archive(archive::Error),
    Regex(regex::Error),
    ParseInt(ParseIntError),
    Zip(zip::result::ZipError),
    Error(Error),
}
