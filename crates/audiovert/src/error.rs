use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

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

#[derive(because::Message)]
pub(crate) enum Message {
    #[message("Cannot set custom bitrate for {0}")]
    CustomBitrate(String),
    #[message("Missing home directory")]
    MissingHomeDir,
    #[message("Aborting due to {0} errors")]
    AbortingDueToErrors(usize),
    #[message("{0}")]
    Failures(String),
    #[message(
        "Linking into the trash, which must be on the same filesystem as the source, leaving source in place"
    )]
    TrashCrossesDevices,
    #[message("Linking into the trash, leaving source in place")]
    TrashLink,
    #[message("Reserving a name in the trash, leaving source in place")]
    TrashReserve,
    #[message("Finding a free name for {0} in the trash")]
    NoTrashName(PathBuf),
    #[message("Renaming into the trash")]
    TrashRename,
    #[message("Removing source after linking it into the trash, leaving it in place")]
    TrashRemoveSource,
    #[message("Reading the source")]
    ReadingSourceContents,
    #[message("Running {0}")]
    Running(PathBuf),
    #[message("Writing the source to ffmpeg")]
    WritingStdin,
    #[message("ffmpeg failed: {0}")]
    FfmpegFailed(ExitStatus),
    #[message("Creating directory {0}")]
    CreatingDirectory(PathBuf),
    #[message("Removing {0}")]
    RemovingFile(PathBuf),
    #[message("Renaming {0}")]
    RenamingFile(PathBuf),
    #[message("Interrupted")]
    Interrupted,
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
    #[message("{0} exists by now, pass `--force` to replace it")]
    DestinationExists(PathBuf),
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
    Archive(archive::Error),
    LoftyParse(lofty::error::FileParseError),
    LoftyEncode(lofty::error::FileEncodingError),
    Error(Error),
}
