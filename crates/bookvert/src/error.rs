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

impl Error {
    /// Format the error with its causes, one per line.
    pub fn report(&self) -> impl fmt::Display + '_ {
        Report(self)
    }
}

/// Formats an error as `Error: message` followed by its numbered causes.
struct Report<'a>(&'a (dyn std::error::Error + 'static));

impl fmt::Display for Report<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Error: {}", self.0)?;

        let mut causes = Vec::new();
        let mut current = self.0.source();

        while let Some(cause) = current {
            causes.push(cause);
            current = cause.source();
        }

        if causes.is_empty() {
            return Ok(());
        }

        write!(f, "\n\nCaused by:")?;

        if let [cause] = &causes[..] {
            return write_cause(f, "    ", cause);
        }

        for (index, cause) in causes.iter().enumerate() {
            write_cause(f, &format!("    {index}: "), cause)?;
        }

        Ok(())
    }
}

/// Writes a cause after `prefix`, aligning any further lines with its first.
fn write_cause(f: &mut fmt::Formatter<'_>, prefix: &str, cause: &dyn fmt::Display) -> fmt::Result {
    let text = cause.to_string();
    let mut lines = text.lines();

    write!(f, "\n{prefix}{}", lines.next().unwrap_or_default())?;

    for line in lines {
        if line.is_empty() {
            writeln!(f)?;
        } else {
            write!(f, "\n{:width$}{line}", "", width = prefix.len())?;
        }
    }

    Ok(())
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
    #[message("Walking {0}")]
    Walking(PathBuf),
    #[message("Reading metadata of {0}")]
    ReadingMetadata(PathBuf),
    #[message("Opening {0}")]
    Opening(PathBuf),
    #[message("Reading pages from {0}")]
    ReadingPages(PathBuf),
    #[message("Writing output")]
    WritingOutput,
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
    #[message("1 volume failed")]
    OneVolumeFailed,
    #[message("{0} volumes failed")]
    VolumesFailed(usize),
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
    Walk(ignore::Error),
    Archive(archive::Error),
    Regex(regex::Error),
    ParseInt(ParseIntError),
    Zip(zip::result::ZipError),
    Error(Error),
}

#[cfg(test)]
mod tests {
    use super::{Context, Error, Message};

    #[test]
    #[allow(clippy::invalid_regex)]
    fn report_numbers_causes_and_aligns_lines() {
        let error: Error = regex::Regex::new("(")
            .with_context(|| Message::ParsingRegex("(".to_owned()))
            .unwrap_err();
        let error = Err::<(), _>(error)
            .context(Message::ParsingPickPredicate("/(/".to_owned()))
            .unwrap_err();

        let expected = "\
Error: Parsing pick predicate '/(/'

Caused by:
    0: Parsing regex '('
    1: regex parse error:
           (
           ^
       error: unclosed group";

        assert_eq!(error.report().to_string(), expected);
    }

    #[test]
    fn report_without_causes() {
        let error = Error::from(Message::MissingPickTarget);
        assert_eq!(error.report().to_string(), "Error: Missing pick target");
    }
}
