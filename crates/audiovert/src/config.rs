use core::cell::RefCell;
use core::error::Error as _;
use core::fmt;

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use archive::Archive;
use fanfare::{Diagnostic, Scope};
use relative_path::{Component, RelativePath, RelativePathBuf};
use terrarium::Filesystem;

use crate::bitrates::Bitrates;
use crate::cli::RunCommand;
use crate::condition::Condition;
use crate::error::{Context, Error, Message, Result};
use crate::format::Format;
use crate::meta;
use crate::shell;
use crate::tasks::{
    Exists, PathError, Task, TaskKind, Tasks, TransferKind, Unreadable, Unsupported,
};

/// Configuration for conversions.
pub(crate) struct Config {
    pub(crate) bitrates: Bitrates,
    pub(crate) conversion: Vec<Condition>,
    pub(crate) dry_run: bool,
    pub(crate) run_command: RunCommand,
    pub(crate) ffmpeg: PathBuf,
    pub(crate) file_ops: FileOps,
    pub(crate) force: bool,
    pub(crate) forced_bitrates: HashSet<Format>,
    pub(crate) fs: Filesystem,
    pub(crate) keep_going: bool,
    pub(crate) meta_dump_error: bool,
    pub(crate) meta_dump: bool,
    pub(crate) meta_internal: bool,
    pub(crate) meta: bool,
    pub(crate) part_ext: String,
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) r#move: bool,
    pub(crate) to_dir: Option<PathBuf>,
    pub(crate) trash_source: bool,
    pub(crate) trash: PathBuf,
}

/// How source files are linked, moved, copied and removed.
pub(crate) struct FileOps {
    pub(crate) hard_link: fn(&Path, &Path) -> io::Result<()>,
    pub(crate) rename: fn(&Path, &Path) -> io::Result<()>,
    pub(crate) copy: fn(&mut dyn io::Read, &mut File) -> io::Result<u64>,
    pub(crate) remove_file: fn(&Path) -> io::Result<()>,
}

impl Default for FileOps {
    fn default() -> Self {
        Self {
            hard_link: |from, to| fs::hard_link(from, to),
            rename: |from, to| fs::rename(from, to),
            copy: |reader, writer| io::copy(reader, writer),
            remove_file: |path| fs::remove_file(path),
        }
    }
}

impl Config {
    fn needs_tags(&self) -> bool {
        self.meta || self.meta_dump || self.meta_dump_error || self.meta_internal
    }

    /// The canonical `--to` and trash directories, which hold what earlier runs
    /// put there. One is searched after all if it, or a directory inside of it,
    /// is given as a path.
    fn left_out(&self) -> Vec<(&'static str, PathBuf)> {
        let canonical_dir = |path: &Path| path.canonicalize().ok().filter(|path| path.is_dir());

        let given = self
            .paths
            .iter()
            .filter_map(|path| canonical_dir(path))
            .collect::<Vec<_>>();

        let dirs = [
            ("the output directory", self.to_dir.as_deref()),
            ("the trash directory", Some(self.trash.as_path())),
        ];

        let mut left_out = Vec::<(_, PathBuf)>::new();

        for (what, dir) in dirs {
            let Some(dir) = dir.and_then(canonical_dir) else {
                continue;
            };

            if given.iter().any(|path| path.starts_with(&dir))
                || left_out.iter().any(|(_, outer)| dir.starts_with(outer))
            {
                continue;
            }

            left_out.retain(|(_, inner)| !inner.starts_with(&dir));
            left_out.push((what, dir));
        }

        left_out
    }

    /// Populate tasks based on configuration.
    pub(crate) fn populate(&self, scope: &Scope, tasks: &mut Tasks) -> Result<()> {
        let mut to_formats = BTreeSet::new();
        let mut sources = Vec::new();
        // Canonical paths of walked files, so overlapping path arguments
        // don't produce the same source twice.
        let mut walked_files = HashSet::new();
        // Normalised destinations planned so far, and the source writing each.
        let mut planned = HashMap::<PathBuf, Source>::new();
        let left_out = self.left_out();
        let mut noted = HashSet::new();

        for walk_path in &self.paths {
            let dir = if walk_path.is_file() {
                let Some(dir) = walk_path.parent() else {
                    // This only happens for empty arguments, so they should
                    // subsequently be ignored.
                    continue;
                };

                dir
            } else {
                walk_path
            };

            let mut pruned = Vec::new();

            if let Ok(root) = walk_path.canonicalize() {
                for (what, dir) in &left_out {
                    let Ok(below) = dir.strip_prefix(&root) else {
                        continue;
                    };

                    let path = walk_path.join(below);

                    if noted.insert(dir) {
                        scope.note(format_args!(
                            "Left out {}, {what}, which is only searched if it is given as a path",
                            shell::path(&path)
                        ));
                    }

                    pruned.push(path);
                }
            }

            let walk = ignore::WalkBuilder::new(walk_path)
                .filter_entry(move |entry| !pruned.iter().any(|path| path == entry.path()))
                .ignore(false)
                .git_ignore(false)
                .git_global(false)
                .git_exclude(false)
                .parents(false)
                .build();

            for f in walk {
                let entry = match f {
                    Ok(entry) => entry,
                    Err(e) => {
                        let (path, cause) = walk_error(&e);
                        let path = path.unwrap_or(walk_path);
                        let message = format_args!("Cannot read: {cause}");
                        tasks.unreadable.push(Unreadable::new(path, message));
                        continue;
                    }
                };

                let walked = entry.path();
                scope.activity(shell::path(walked));

                let is_link = entry.depth() > 0 && entry.path_is_symlink();

                let metadata = match fs::metadata(walked) {
                    Ok(metadata) => metadata,
                    Err(e) if is_link => {
                        let message = format_args!("Skipped, cannot follow the symlink: {e}");
                        scope.emit(Diagnostic::warning(message).file(shell::path(walked)));
                        continue;
                    }
                    Err(e) => {
                        let message = format_args!("Cannot read: {e}");
                        tasks.unreadable.push(Unreadable::new(walked, message));
                        continue;
                    }
                };

                if is_link && metadata.is_dir() {
                    let diagnostic = Diagnostic::warning("Skipped, a symlink to a directory");
                    scope.emit(diagnostic.file(shell::path(walked)));
                }

                if !metadata.is_file() {
                    continue;
                }

                let canonical = match walked.canonicalize() {
                    Ok(canonical) => canonical,
                    Err(e) => {
                        let message = format_args!("Cannot read: {e}");
                        tasks.unreadable.push(Unreadable::new(walked, message));
                        continue;
                    }
                };

                if !walked_files.insert(canonical.clone()) {
                    continue;
                }

                let Some(ext) = walked.extension().and_then(|s| s.to_str()) else {
                    continue;
                };

                if let Some(kind) = Archive::from_ext(ext) {
                    let archive_id = tasks.db.push_archive(SourceArchive {
                        kind,
                        path: walked.to_owned(),
                    });

                    let result = kind.enumerate(
                        &self.fs,
                        walked,
                        &mut |path, _| {
                            sources.push(Source::Archive {
                                archive: archive_id,
                                path: path.to_owned(),
                            });

                            Ok(())
                        },
                        &mut |name| {
                            let name = shell::escape_str(name);
                            let message = format_args!("Skipped unsafe entry name {name}");
                            scope.emit(Diagnostic::warning(message).file(shell::path(walked)));
                        },
                    );

                    if let Err(e) = result {
                        // Some entries might have been found before it failed.
                        sources.clear();

                        // The error itself repeats the path.
                        let cause = match e.source() {
                            Some(cause) => cause.to_string(),
                            None => e.to_string(),
                        };

                        let message = format_args!("Cannot read archive: {cause}");
                        tasks.unreadable.push(Unreadable::new(walked, message));
                        continue;
                    }
                } else {
                    let file = tasks.db.push_file(walked.to_owned());
                    let source = Source::File { file };
                    sources.push(source);
                }

                for source in sources.drain(..) {
                    let source_ext = tasks.db.ext(&source)?;

                    let Some(from) = source_ext.and_then(Format::from_ext) else {
                        let ext = source_ext.unwrap_or_default().to_owned();
                        tasks.unsupported.push(Unsupported { source, ext });

                        continue;
                    };

                    to_formats.clear();

                    for conversion in &self.conversion {
                        to_formats.extend(conversion.to_format(from));
                    }

                    let mut meta = None;
                    let mut meta_errors = Vec::new();

                    let id_parts = if self.needs_tags() {
                        match meta::Parts::from_path(
                            &self.fs,
                            &source,
                            &tasks.db,
                            &mut meta_errors,
                            &mut meta,
                        ) {
                            Ok(id_parts) => id_parts,
                            Err(e) => {
                                tasks.errors.push(PathError::new(
                                    source,
                                    format_args!("Cannot read tags: {e:#}"),
                                ));
                                continue;
                            }
                        }
                    } else {
                        None
                    };

                    if let Some(meta) = meta {
                        tasks.meta.insert(source.clone(), meta);
                    }

                    let meta_parts = if self.meta {
                        let Some(id_parts) = id_parts else {
                            tasks.errors.push(PathError {
                                notes: meta_errors,
                                hint: Some("pass `--meta-dump-error` to see the tags it has"),
                                ..PathError::new(
                                    source,
                                    "Missing tags which are needed by `--meta`",
                                )
                            });
                            continue;
                        };

                        Some(id_parts)
                    } else {
                        None
                    };

                    // Moving the source takes it away from every other task
                    // reading it, so that comes last.
                    let mut move_task = None;

                    for &to in &to_formats {
                        let mut pre_remove = Vec::new();

                        let to_path = if let Some(to_dir) = &self.to_dir {
                            match &meta_parts {
                                Some(meta_parts) => {
                                    let mut to_path = to_dir.to_path_buf();
                                    meta_parts.append_to(&mut to_path);
                                    to_path.add_extension(to.ext());
                                    to_path
                                }
                                None => {
                                    let mut to_path = to_dir.clone();
                                    tasks.db.to_dir_path(&source, dir, &mut to_path)?;
                                    to_path.set_extension(to.ext());
                                    to_path
                                }
                            }
                        } else {
                            match &meta_parts {
                                Some(meta_parts) => {
                                    let mut to_path = dir.to_path_buf();
                                    meta_parts.append_to(&mut to_path);
                                    to_path.add_extension(to.ext());
                                    to_path
                                }
                                None => {
                                    let mut to_path = tasks.db.to_path(&source)?;
                                    to_path.set_extension(to.ext());
                                    to_path
                                }
                            }
                        };

                        let base = match (&self.to_dir, &meta_parts) {
                            (Some(to_dir), _) => Some(to_dir.as_path()),
                            (None, Some(_)) => Some(dir),
                            (None, None) => None,
                        };

                        if let Some(base) = base
                            && !is_under(&to_path, base)
                        {
                            tasks.errors.push(PathError::new(
                                source.clone(),
                                format_args!(
                                    "Output {} is outside of {}",
                                    shell::path(&to_path),
                                    shell::path(base)
                                ),
                            ));

                            if let Source::File { file } = source {
                                tasks.keep_files.insert(file);
                            }

                            continue;
                        }

                        // A source might be a link to what is its destination.
                        if let Source::File { file } = source
                            && (is_same_entry(tasks.db.file(file)?, &to_path)
                                || is_same_entry(&canonical, &to_path))
                        {
                            tasks.keep_files.insert(file);
                            continue;
                        }

                        match planned.entry(normalize(&to_path)?) {
                            Entry::Occupied(e) => {
                                tasks.errors.push(PathError::new(
                                    source.clone(),
                                    format_args!(
                                        "Output {} is also the output of {}",
                                        shell::path(&to_path),
                                        tasks.db.describe(e.get())?
                                    ),
                                ));

                                if let Source::File { file } = source {
                                    tasks.keep_files.insert(file);
                                }

                                continue;
                            }
                            Entry::Vacant(e) => {
                                e.insert(source.clone());
                            }
                        }

                        // A dangling symlink is there too.
                        let found = fs::symlink_metadata(&to_path).is_ok();
                        let exists = found && !self.force;
                        let replaces = found && self.force;

                        if exists {
                            // A symlink to the source needs it to stay, and a
                            // dangling one doesn't have its contents.
                            if let Source::File { file } = source
                                && !to_path.canonicalize().is_ok_and(|p| p != canonical)
                            {
                                tasks.keep_files.insert(file);
                            }

                            tasks.already_exists.push(Exists {
                                source: source.clone(),
                                path: to_path.clone(),
                            });
                        }

                        let part_path = to_path.with_added_extension(&self.part_ext);

                        if fs::symlink_metadata(&part_path).is_ok() {
                            pre_remove.push(("partial file", part_path.clone()));
                        }

                        let kind = if from == to && !self.forced_bitrates.contains(&from) {
                            TaskKind::Transfer {
                                kind: match source {
                                    Source::File { .. } => {
                                        if self.r#move {
                                            TransferKind::Move
                                        } else {
                                            TransferKind::Link
                                        }
                                    }
                                    Source::Archive { .. } => TransferKind::Copy,
                                },
                            }
                        } else {
                            TaskKind::Convert { to }
                        };

                        let is_move = kind.is_move();

                        let task = Task {
                            kind,
                            source: source.clone(),
                            to_path,
                            part_path,
                            replaces,
                            exists,
                            completed: exists && pre_remove.is_empty(),
                            pre_remove,
                        };

                        if is_move {
                            move_task = Some(task);
                        } else {
                            tasks.tasks.push(task);
                        }
                    }

                    tasks.tasks.extend(move_task);
                }
            }
        }

        Ok(())
    }
}

/// The path which walking failed at, and the cause without that path.
fn walk_error(e: &ignore::Error) -> (Option<&Path>, String) {
    let mut e = e;
    let mut at = None;

    loop {
        e = match e {
            ignore::Error::WithPath { path, err } => {
                at = Some(path.as_path());
                err
            }
            ignore::Error::WithDepth { err, .. } => err,
            _ => break,
        };
    }

    let cause = match e.io_error().and_then(|e| e.source()) {
        Some(cause) => cause.to_string(),
        None => e.to_string(),
    };

    (at, cause)
}

/// Fail if `to` exists, unless `force` allows for replacing it.
fn check_replace(to: &Path, force: bool) -> Result<()> {
    if !force && fs::symlink_metadata(to).is_ok() {
        return Err(Error::from(Message::DestinationExists(to.to_owned())));
    }

    Ok(())
}

/// Test if a failure to hard link might be since the filesystem has no hard
/// links, or since they can't be made to this file or to that filesystem.
pub(crate) fn is_link_unsupported(e: &io::Error) -> bool {
    // Linux gives `EPERM` for a filesystem without hard links, and other unixes
    // `ENOTSUP`. Windows gives `ERROR_INVALID_FUNCTION` or
    // `ERROR_NOT_SUPPORTED`, which have no kind of their own.
    matches!(
        e.kind(),
        io::ErrorKind::CrossesDevices
            | io::ErrorKind::Unsupported
            | io::ErrorKind::PermissionDenied
    ) || (cfg!(windows) && matches!(e.raw_os_error(), Some(1 | 50)))
}

/// Copy a file which can't be linked or renamed.
///
/// This is synced, since the source might be removed next, and since a network
/// filesystem might not report a failed write before that.
fn copy_file(file_ops: &FileOps, from: &Path, to: &Path) -> io::Result<()> {
    let mut reader = File::open(from)?;
    let metadata = reader.metadata()?;
    let mut writer = File::create(to)?;
    (file_ops.copy)(&mut reader, &mut writer)?;

    // Not every filesystem has these, and the contents are what matters.
    if let Ok(modified) = metadata.modified() {
        _ = writer.set_modified(modified);
    }

    _ = writer.set_permissions(metadata.permissions());
    writer.sync_all()
}

/// Rename `part_path` to `to`, which with `force` replaces it in one step if it
/// exists.
pub(crate) fn replace(part_path: &Path, to: &Path, force: bool) -> Result<()> {
    check_replace(to, force)?;
    fs::rename(part_path, to).with_context(|| Message::RenamingFile(part_path.to_owned()))?;

    // Renaming does nothing if both paths are links to the same file.
    match fs::remove_file(part_path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            Err(e).with_context(|| Message::RemovingFile(part_path.to_owned()))
        }
        _ => Ok(()),
    }
}

/// Test that `path` lexically stays under `base`.
fn is_under(path: &Path, base: &Path) -> bool {
    path.strip_prefix(base).is_ok_and(|rest| {
        let mut components = rest.components().peekable();
        components.peek().is_some()
            && components.all(|c| matches!(c, std::path::Component::Normal(_)))
    })
}

/// Test if both paths name the same directory entry, however they are written.
///
/// Two hard links to the same file are different entries.
pub(crate) fn is_same_entry(a: &Path, b: &Path) -> bool {
    let (Some(a_name), Some(b_name)) = (a.file_name(), b.file_name()) else {
        return false;
    };

    let b_dir = parent_dir(b);

    if !is_same_file(parent_dir(a), b_dir) {
        return false;
    }

    // If the filesystem ignores case, a name can exist without being listed.
    a_name == b_name || (is_same_file(a, b) && !is_listed(b_dir, b_name))
}

fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

#[cfg(unix)]
fn is_same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    let (Ok(a), Ok(b)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };

    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn is_same_file(a: &Path, b: &Path) -> bool {
    let (Ok(a), Ok(b)) = (a.canonicalize(), b.canonicalize()) else {
        return false;
    };

    a == b
}

/// Test if `dir` has an entry with exactly this name.
fn is_listed(dir: &Path, name: &OsStr) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| entries.flatten().any(|e| e.file_name() == name))
}

/// Normalise a path that might not exist yet, by canonicalising its deepest
/// existing ancestor.
fn normalize(path: &Path) -> Result<PathBuf> {
    let mut rest = Vec::new();
    let mut current = path;

    loop {
        if let Ok(canonical) = current.canonicalize() {
            let mut out = canonical;
            out.extend(rest.iter().rev());
            return Ok(out);
        }

        let (Some(parent), Some(name)) = (current.parent(), current.file_name()) else {
            let mut out = std::path::absolute(current)
                .with_context(|| Message::MakingAbsolute(current.to_owned()))?;
            out.extend(rest.iter().rev());
            return Ok(out);
        };

        rest.push(name);
        current = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
    }
}

/// The location and characteristics of a source archive.
///
/// This is referenced by an [`ArchiveId`].
#[derive(Clone)]
pub(crate) struct SourceArchive {
    /// Kind of the archive.
    pub(crate) kind: Archive,
    /// Path to the archive.
    pub(crate) path: PathBuf,
}

impl SourceArchive {
    /// Get the contents of a file inside the archive.
    pub(crate) fn contents(&self, fs: &Filesystem, path: &RelativePath) -> Result<Vec<u8>> {
        match self
            .kind
            .contents(fs, &self.path, path)
            .with_context(|| Message::ReadingArchive(self.path.clone()))?
        {
            Some(contents) => Ok(contents),
            None => Err(self.not_found(path)),
        }
    }

    /// Decode every entry with a supported audio extension in one pass.
    fn read_audio(&self, fs: &Filesystem) -> Result<HashMap<RelativePathBuf, Vec<u8>>> {
        let mut entries = HashMap::new();

        self.kind
            .read(fs, &self.path, &mut |e| {
                let Some(path) = e.path() else {
                    return Ok(());
                };

                // The first entry of a duplicated name wins, as with `contents`.
                if path.extension().and_then(Format::from_ext).is_none()
                    || entries.contains_key(path)
                {
                    return Ok(());
                }

                let path = path.to_owned();
                let mut contents = Vec::new();
                e.read_to_end(&mut contents)?;
                entries.insert(path, contents);
                Ok(())
            })
            .with_context(|| Message::ReadingArchive(self.path.clone()))?;

        Ok(entries)
    }

    fn not_found(&self, path: &RelativePath) -> Error {
        Error::from(Message::NotFoundInArchive {
            archive: self.path.clone(),
            path: path.to_owned(),
        })
    }
}

/// Decoded audio entries of the most recently read 7z or rar archive.
///
/// These formats can only be read sequentially, and solid 7z blocks decode
/// from their start, so reading entries one at a time is quadratic. Sources of
/// one archive are scanned and processed together, so holding a single archive
/// bounds memory without decoding it more than once per pass.
struct ArchiveCache {
    archive: ArchiveId,
    /// `None` if decoding the whole archive failed, in which case entries are
    /// read one at a time so that each reports its own error.
    entries: Option<HashMap<RelativePathBuf, Vec<u8>>>,
}

/// Unique and internal identifier for a source file.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FileId(usize);

impl fmt::Display for FileId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Unique and internal identifier for a source archive.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ArchiveId(usize);

impl fmt::Display for ArchiveId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Data associated with tasks.
pub(crate) struct Db {
    archives: Vec<SourceArchive>,
    files: Vec<PathBuf>,
    cache: RefCell<Option<ArchiveCache>>,
}

impl Db {
    /// Construct a new collection of archives.
    pub(crate) fn new() -> Self {
        Db {
            archives: Vec::new(),
            files: Vec::new(),
            cache: RefCell::new(None),
        }
    }

    /// Get a file by its identifier.
    #[inline]
    pub(crate) fn file(&self, id: FileId) -> Result<&Path> {
        let Some(file) = self.files.get(id.0) else {
            return Err(Error::from(Message::InvalidFileId(id)));
        };

        Ok(file)
    }

    /// Get an archive by its identifier.
    #[inline]
    pub(crate) fn archive(&self, id: ArchiveId) -> Result<&SourceArchive> {
        let Some(archive) = self.archives.get(id.0) else {
            return Err(Error::from(Message::InvalidArchiveId(id)));
        };

        Ok(archive)
    }

    /// Push a file to the collection.
    #[inline]
    pub(crate) fn push_file(&mut self, file: PathBuf) -> FileId {
        let id = FileId(self.files.len());
        self.files.push(file);
        id
    }

    /// Push an archive to the collection.
    #[inline]
    pub(crate) fn push_archive(&mut self, archive: SourceArchive) -> ArchiveId {
        let id = ArchiveId(self.archives.len());
        self.archives.push(archive);
        id
    }

    /// Get the contents of the source file.
    pub(crate) fn archive_contents(
        &self,
        fs: &Filesystem,
        id: ArchiveId,
        path: &RelativePath,
    ) -> Result<Vec<u8>> {
        let archive = self.archive(id)?;

        if archive.kind == Archive::Zip {
            return archive.contents(fs, path);
        }

        let mut cache = self.cache.borrow_mut();

        if cache.as_ref().is_none_or(|c| c.archive != id) {
            // Release the previous archive before decoding the next one.
            *cache = None;

            *cache = Some(ArchiveCache {
                archive: id,
                entries: archive.read_audio(fs).ok(),
            });
        }

        match cache.as_ref().and_then(|c| c.entries.as_ref()) {
            Some(entries) => match entries.get(path) {
                Some(contents) => Ok(contents.clone()),
                None => Err(archive.not_found(path)),
            },
            None => archive.contents(fs, path),
        }
    }

    /// Append the relative source path to the given path.
    pub(crate) fn to_dir_path(
        &self,
        source: &Source,
        base: &Path,
        to_path: &mut PathBuf,
    ) -> Result<()> {
        match source {
            Source::File { file } => {
                let file = self.file(*file)?;

                let Ok(suffix) = file.strip_prefix(base) else {
                    return Err(Error::from(Message::InvalidBasePath));
                };

                to_path.push(suffix);
            }
            Source::Archive { archive, path } => {
                let archive = self.archive(*archive)?;

                let Ok(suffix) = archive.path.strip_prefix(base) else {
                    return Err(Error::from(Message::InvalidBasePath));
                };

                if let Some(parent) = suffix.parent() {
                    to_path.push(parent);
                }

                if let Some(file_stem) = archive.path.file_stem() {
                    to_path.push(file_stem);
                }

                for c in path.components() {
                    match c {
                        Component::CurDir => {}
                        Component::ParentDir => {
                            return Err(Error::from(Message::InvalidArchivePath(path.clone())));
                        }
                        Component::Normal(s) => {
                            to_path.push(s);
                        }
                    }
                }
            }
        }

        Ok(())
    }

    /// Convert an in-place source path to a regular filesystem path.
    pub(crate) fn to_path(&self, source: &Source) -> Result<PathBuf> {
        match source {
            Source::File { file } => Ok(self.file(*file)?.to_owned()),
            Source::Archive { archive, path } => {
                let archive = self
                    .archive(*archive)
                    .context(Message::NoArchiveDirectory)?;

                let mut to_path = archive.path.clone();

                to_path.pop();

                if let Some(stem) = archive.path.file_stem() {
                    to_path.push(stem);
                }

                for c in path.components() {
                    match c {
                        Component::CurDir => {}
                        Component::ParentDir => {
                            return Err(Error::from(Message::InvalidArchivePath(path.clone())));
                        }
                        Component::Normal(s) => {
                            to_path.push(s);
                        }
                    }
                }

                Ok(to_path)
            }
        }
    }

    /// Test if `to` is the source itself, or the file it points at if it is a
    /// symlink.
    pub(crate) fn is_own_destination(&self, source: &Source, to: &Path) -> Result<bool> {
        let Some(file) = self.as_file(source)? else {
            return Ok(false);
        };

        Ok(is_same_entry(file, to)
            || file
                .canonicalize()
                .is_ok_and(|file| is_same_entry(&file, to)))
    }

    /// Hard link the source to `to`, which must not exist, or copy it there if
    /// that is on another filesystem or on one without hard links. Returns which
    /// of the two it was.
    ///
    /// If the source is a symlink, this is done to the file it points at.
    pub(crate) fn link_to(
        &self,
        fs: &Filesystem,
        file_ops: &FileOps,
        source: &Source,
        to: &Path,
    ) -> Result<TransferKind> {
        let Some(file) = self.as_file(source)? else {
            return Err(Error::from(Message::LinkFromArchive));
        };

        let file = file
            .canonicalize()
            .with_context(|| Message::Canonicalizing(file.to_owned()))?;

        match (file_ops.hard_link)(&file, to) {
            Ok(()) => Ok(TransferKind::Link),
            Err(e) if is_link_unsupported(&e) => {
                self.copy_to(fs, file_ops, source, to)?;
                Ok(TransferKind::Copy)
            }
            Err(e) => Err(e).context(Message::CreatingHardLink),
        }
    }

    /// Copy the source to `to`.
    pub(crate) fn copy_to(
        &self,
        fs: &Filesystem,
        file_ops: &FileOps,
        source: &Source,
        to: &Path,
    ) -> Result<()> {
        match source {
            Source::Archive { archive, path } => {
                let contents = self.archive_contents(fs, *archive, path)?;
                let mut writer = File::create(to).context(Message::WritingFile)?;

                (file_ops.copy)(&mut contents.as_slice(), &mut writer)
                    .context(Message::WritingFile)?;
            }
            Source::File { file } => {
                copy_file(file_ops, self.file(*file)?, to).context(Message::CopyingFile)?;
            }
        }

        Ok(())
    }

    /// Move the source to `to` by renaming it, replacing `to` with `force`.
    ///
    /// Returns `false` with nothing done if that can't be used, since the source
    /// is a symlink or `to` is on another filesystem.
    pub(crate) fn rename_to(
        &self,
        file_ops: &FileOps,
        source: &Source,
        to: &Path,
        part_path: &Path,
        force: bool,
    ) -> Result<bool> {
        let Some(file) = self.as_file(source)? else {
            return Err(Error::from(Message::MoveFromArchive));
        };

        let metadata = fs::symlink_metadata(file).context(Message::MovingFile)?;

        if metadata.is_symlink() {
            return Ok(false);
        }

        check_replace(to, force)?;

        match (file_ops.rename)(file, to) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => return Ok(false),
            Err(e) => return Err(e).context(Message::MovingFile),
        }

        if fs::symlink_metadata(file).is_err() {
            return Ok(true);
        }

        // Renaming does nothing if both paths are links to the same file. They
        // might even be the same directory entry, so the source can't just be
        // removed. Moving it aside first is safe in both cases.
        fs::rename(file, part_path).context(Message::MovingFile)?;

        if let Err(e) = replace(part_path, to, true) {
            fs::rename(part_path, file)
                .with_context(|| Message::RenamingFile(part_path.to_owned()))?;
            return Err(e);
        }

        Ok(true)
    }

    /// Get the extension of the source file.
    pub(crate) fn ext<'a>(&'a self, source: &'a Source) -> Result<Option<&'a str>> {
        match source {
            Source::File { file } => Ok(self.file(*file)?.extension().and_then(|s| s.to_str())),
            Source::Archive { path, .. } => Ok(path.extension()),
        }
    }

    /// Describe a source in one line.
    pub(crate) fn describe(&self, source: &Source) -> Result<String> {
        match source {
            Source::File { file } => Ok(shell::path(self.file(*file)?).to_string()),
            Source::Archive { archive, path } => {
                let archive = self.archive(*archive)?;
                Ok(format!("{}:/{path}", shell::path(&archive.path)))
            }
        }
    }

    /// Get the file path if the source is a regular file.
    pub(crate) fn as_file<'a>(&'a self, source: &'a Source) -> Result<Option<&'a Path>> {
        match source {
            Source::File { file } => Ok(Some(self.file(*file)?)),
            Source::Archive { .. } => Ok(None),
        }
    }
}

/// A source file for conversion or transfer.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum Source {
    /// A regular file in the filesystem.
    File {
        /// The path to the file.
        file: FileId,
    },
    /// A file inside an archive.
    Archive {
        /// Archive identifier.
        archive: ArchiveId,
        /// Path inside the archive.
        path: RelativePathBuf,
    },
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::is_under;

    #[test]
    fn under_base() {
        assert!(is_under(Path::new("out/a/b.mp3"), Path::new("out")));
        assert!(is_under(Path::new("/x/out/a"), Path::new("/x/out/")));
        assert!(!is_under(Path::new("out/../a.mp3"), Path::new("out")));
        assert!(!is_under(Path::new("out/a/../../b"), Path::new("out")));
        assert!(!is_under(Path::new("other/a.mp3"), Path::new("out")));
        assert!(!is_under(Path::new("out"), Path::new("out")));
    }
}
