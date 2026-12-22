use core::fmt;

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::config::{Db, FileId, Source};
use crate::format::Format;
use crate::meta::Meta;

pub(crate) struct Tasks {
    pub(crate) errors: Vec<PathError>,
    pub(crate) unreadable: Vec<Unreadable>,
    /// Source files that must not be trashed or moved away.
    pub(crate) keep_files: HashSet<FileId>,
    pub(crate) tasks: Vec<Task>,
    pub(crate) already_exists: Vec<Exists>,
    pub(crate) unsupported: Vec<Unsupported>,
    pub(crate) db: Db,
    pub(crate) meta: HashMap<Source, Meta>,
}

impl Tasks {
    pub(crate) fn new() -> Self {
        Self {
            errors: Vec::new(),
            unreadable: Vec::new(),
            keep_files: HashSet::new(),
            tasks: Vec::new(),
            already_exists: Vec::new(),
            unsupported: Vec::new(),
            db: Db::new(),
            meta: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum TransferKind {
    Copy,
    Link,
    Move,
}

impl fmt::Display for TransferKind {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransferKind::Copy => write!(f, "copied"),
            TransferKind::Link => write!(f, "linked"),
            TransferKind::Move => write!(f, "moved"),
        }
    }
}

/// The kind of a task.
pub(crate) enum TaskKind {
    /// Convert from one format to another.
    Convert {
        /// Format to convert to.
        to: Format,
    },
    /// Transfer from source to destination.
    Transfer {
        /// The kind of the transfer.
        kind: TransferKind,
    },
}

impl TaskKind {
    pub(crate) fn is_move(&self) -> bool {
        matches!(
            self,
            TaskKind::Transfer {
                kind: TransferKind::Move
            }
        )
    }
}

/// A problem with a source which keeps it from being planned.
pub(crate) struct PathError {
    pub(crate) source: Source,
    pub(crate) message: String,
    pub(crate) notes: Vec<String>,
    pub(crate) hint: Option<&'static str>,
}

impl PathError {
    pub(crate) fn new(source: Source, message: impl fmt::Display) -> Self {
        Self {
            source,
            message: message.to_string(),
            notes: Vec::new(),
            hint: None,
        }
    }
}

/// A directory, file or archive which its sources can't be read from.
pub(crate) struct Unreadable {
    pub(crate) path: PathBuf,
    pub(crate) message: String,
}

impl Unreadable {
    pub(crate) fn new(path: &Path, message: impl fmt::Display) -> Self {
        Self {
            path: path.to_owned(),
            message: message.to_string(),
        }
    }
}

/// A prepared task for conversion or transfer.
pub(crate) struct Task {
    pub(crate) kind: TaskKind,
    pub(crate) source: Source,
    pub(crate) to_path: PathBuf,
    /// What is to be `to_path` until it is complete.
    pub(crate) part_path: PathBuf,
    /// The destination exists, and is to be replaced.
    pub(crate) replaces: bool,
    /// The destination already exists, so only `pre_remove` is left to do.
    pub(crate) exists: bool,
    /// Set once the destination is in place.
    pub(crate) completed: bool,
    pub(crate) pre_remove: Vec<(&'static str, PathBuf)>,
}

pub(crate) struct Trash {
    pub(crate) path: PathBuf,
    pub(crate) name: OsString,
}

pub(crate) struct Exists {
    pub(crate) source: Source,
    pub(crate) path: PathBuf,
}

pub(crate) struct Unsupported {
    pub(crate) source: Source,
    pub(crate) ext: String,
}
