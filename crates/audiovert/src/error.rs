use core::fmt;

use std::io;
use std::path::PathBuf;

use relative_path::RelativePathBuf;

pub(crate) use because::Context;

use crate::config::{ArchiveId, FileId};

pub(crate) type Result<T, E = Error> = core::result::Result<T, E>;

/// Error raised by `audiovert`.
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
pub(crate) struct Report<'a>(pub(crate) &'a (dyn std::error::Error + 'static));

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
    #[message("Cannot set custom bitrate for {0}")]
    CustomBitrate(String),
    #[message("Missing home directory")]
    MissingHomeDir,
    #[message("Aborting due to previous errors, use --keep-going to ignore.")]
    AbortingDueToErrors,
    #[message("{0}")]
    Failures(String),
    #[message(
        "Linking into the trash, which must be on the same filesystem as the source, leaving source in place"
    )]
    TrashCrossesDevices,
    #[message("Linking into the trash, leaving source in place")]
    TrashLink,
    #[message("Removing source after linking it into the trash, leaving it in place")]
    TrashRemoveSource,
    #[message("reading source contents")]
    ReadingSourceContents,
    #[message("spawning process")]
    SpawningProcess,
    #[message("writing to stdin")]
    WritingStdin,
    #[message("missing stdin")]
    MissingStdin,
    #[message("waiting for process")]
    WaitingForProcess,
    #[message("Writing output")]
    WritingOutput,
    #[message("Walking {0}")]
    Walking(PathBuf),
    #[message("Canonicalizing {0}")]
    Canonicalizing(PathBuf),
    #[message("Making {0} absolute")]
    MakingAbsolute(PathBuf),
    #[message("Reading archive {0}")]
    ReadingArchive(PathBuf),
    #[message("not found in archive: {archive}: {path}")]
    NotFoundInArchive {
        archive: PathBuf,
        path: RelativePathBuf,
    },
    #[message("invalid file id: {0}")]
    InvalidFileId(FileId),
    #[message("invalid archive id: {0}")]
    InvalidArchiveId(ArchiveId),
    #[message("invalid base path")]
    InvalidBasePath,
    #[message("invalid path in archive: {0}")]
    InvalidArchivePath(RelativePathBuf),
    #[message("no archive directory")]
    NoArchiveDirectory,
    #[message("cannot link from archive")]
    LinkFromArchive,
    #[message("cannot move from archive")]
    MoveFromArchive,
    #[message("writing file")]
    WritingFile,
    #[message("creating hard link")]
    CreatingHardLink,
    #[message("moving file")]
    MovingFile,
    #[message("copying file")]
    CopyingFile,
    #[message("Reading {0}")]
    ReadingAudio(PathBuf),
    #[message("Reading {0} in archive")]
    ReadingAudioInArchive(RelativePathBuf),
    #[message("Opening {0}")]
    OpeningAudio(PathBuf),
    #[message("Saving tags to {0}")]
    SavingTags(PathBuf),
}

#[derive(Debug, because::Source)]
enum Source {
    Io(io::Error),
    Walk(ignore::Error),
    Archive(archive::Error),
    LoftyParse(lofty::error::FileParseError),
    LoftyEncode(lofty::error::FileEncodingError),
    Error(Error),
}
