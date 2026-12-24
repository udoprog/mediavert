//! Walking the directories of a [`Filesystem`].

use core::error;
use core::fmt;
use core::iter::FusedIterator;

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::vec;

use terrarium_core::{FileType, Filesystem};

type Result<T, E = Error> = core::result::Result<T, E>;

/// Something found by a [`Walk`].
#[derive(Debug)]
pub struct Entry {
    path: PathBuf,
    depth: usize,
    file_type: FileType,
    is_symlink: bool,
}

impl Entry {
    /// The path of the entry, which starts with the root as it was given.
    #[inline]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Convert into the path of the entry.
    #[inline]
    pub fn into_path(self) -> PathBuf {
        self.path
    }

    /// How far below the root the entry is, which is zero for the root.
    #[inline]
    pub fn depth(&self) -> usize {
        self.depth
    }

    /// The type of the entry. This is a symlink for one which is not followed,
    /// and for a root which leads to a directory.
    #[inline]
    pub fn file_type(&self) -> FileType {
        self.file_type
    }

    /// Test if the path is a symlink, also where the type is that of the file
    /// which it leads to.
    #[inline]
    pub fn is_symlink(&self) -> bool {
        self.is_symlink
    }
}

/// A path which could not be read during a [`Walk`].
#[derive(Debug)]
pub struct Error {
    path: PathBuf,
    error: io::Error,
}

impl Error {
    fn new(path: &Path, error: io::Error) -> Self {
        Self {
            path: path.to_owned(),
            error,
        }
    }

    /// The path which could not be read.
    #[inline]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Why the path could not be read.
    #[inline]
    pub fn io_error(&self) -> &io::Error {
        &self.error
    }
}

impl fmt::Display for Error {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: failed to read", self.path.display())
    }
}

impl error::Error for Error {
    #[inline]
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        Some(&self.error)
    }
}

/// A walk over a path and everything below it, giving each directory before
/// what is in it, in the order the filesystem lists it.
///
/// Entries with a name starting with `.` are skipped, except for the root.
/// Symlinks are given but not followed, except for the root. What can't be read
/// is given as an error, after which the walk goes on.
///
/// # Examples
///
/// ```
/// use std::path::Path;
///
/// use mediavert_archive::walk::Walk;
/// use terrarium::{Filesystem, Memory};
///
/// let memory = Memory::new();
/// memory.put("/in/a.zip", b"")?;
/// memory.put("/in/out/b.zip", b"")?;
/// let fs = Filesystem::from(memory);
///
/// let mut files = Vec::new();
///
/// for entry in Walk::new(&fs, Path::new("/in"), |e| e.path().ends_with("out")) {
///     let entry = entry?;
///
///     if entry.file_type().is_file() {
///         files.push(entry.into_path());
///     }
/// }
///
/// assert_eq!(files, [Path::new("/in/a.zip")]);
/// # Ok::<_, Box<dyn std::error::Error>>(())
/// ```
pub struct Walk<'a, P> {
    fs: &'a Filesystem,
    prune: P,
    root: Option<&'a Path>,
    /// The directory which was given last, and the depth of what is in it. It
    /// is only read once the walk goes on.
    pending: Option<(PathBuf, usize)>,
    /// What is left of each directory being walked. They are listed in full, so
    /// that none is held open.
    stack: Vec<vec::IntoIter<Result<Entry>>>,
}

impl<'a, P> Walk<'a, P>
where
    P: FnMut(&Entry) -> bool,
{
    /// Walk `root`. Entries below it which `prune` returns `true` for are left
    /// out, and if they are directories they are not read.
    pub fn new(fs: &'a Filesystem, root: &'a Path, prune: P) -> Self {
        Self {
            fs,
            prune,
            root: Some(root),
            pending: None,
            stack: Vec::new(),
        }
    }

    fn walk_root(&mut self, root: &Path) -> io::Result<Entry> {
        let mut file_type = self.fs.symlink_metadata(root)?.file_type();
        let is_symlink = file_type.is_symlink();
        let mut is_dir = file_type.is_dir();

        if is_symlink {
            let target = self.fs.metadata(root)?.file_type();
            is_dir = target.is_dir();

            if target.is_file() {
                file_type = target;
            }
        }

        if is_dir {
            self.pending = Some((root.to_owned(), 1));
        }

        Ok(Entry {
            path: root.to_owned(),
            depth: 0,
            file_type,
            is_symlink,
        })
    }
}

/// List what is in `dir` and not hidden.
fn list(fs: &Filesystem, dir: &Path, depth: usize) -> Result<Vec<Result<Entry>>> {
    let mut out = Vec::new();

    for entry in fs.read_dir(dir).map_err(|e| Error::new(dir, e))? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                out.push(Err(Error::new(dir, e)));
                continue;
            }
        };

        let name = entry.file_name();

        if is_hidden(&name) {
            continue;
        }

        let path = dir.join(name);

        out.push(match entry.file_type() {
            Ok(file_type) => Ok(Entry {
                path,
                depth,
                file_type,
                is_symlink: file_type.is_symlink(),
            }),
            Err(e) => Err(Error::new(&path, e)),
        });
    }

    Ok(out)
}

fn is_hidden(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b".")
}

impl<P> Iterator for Walk<'_, P>
where
    P: FnMut(&Entry) -> bool,
{
    type Item = Result<Entry>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(root) = self.root.take() {
            return Some(self.walk_root(root).map_err(|e| Error::new(root, e)));
        }

        if let Some((dir, depth)) = self.pending.take() {
            match list(self.fs, &dir, depth) {
                Ok(entries) => self.stack.push(entries.into_iter()),
                Err(e) => return Some(Err(e)),
            }
        }

        loop {
            let Some(entry) = self.stack.last_mut()?.next() else {
                self.stack.pop();
                continue;
            };

            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => return Some(Err(e)),
            };

            if (self.prune)(&entry) {
                continue;
            }

            if entry.file_type.is_dir() {
                self.pending = Some((entry.path.clone(), entry.depth.saturating_add(1)));
            }

            return Some(Ok(entry));
        }
    }
}

impl<P> FusedIterator for Walk<'_, P> where P: FnMut(&Entry) -> bool {}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};

    use terrarium::Memory;
    use terrarium_core::Filesystem;

    use super::{Entry, Walk};

    fn memory(files: &[&str]) -> Memory {
        let memory = Memory::new();

        for file in files {
            memory.put(file, b"contents").unwrap();
        }

        memory
    }

    fn kind(entry: &Entry) -> &'static str {
        let ty = entry.file_type();

        match (ty.is_dir(), ty.is_file(), ty.is_symlink()) {
            (true, false, false) => "dir",
            (false, true, false) => "file",
            (false, false, true) => "symlink",
            _ => panic!("{entry:?}"),
        }
    }

    /// Walks `root` without `pruned`, returning the path, depth, type and
    /// whether it is a symlink of each entry, and the errors.
    #[allow(clippy::type_complexity)]
    fn walk(
        memory: &Memory,
        root: &str,
        pruned: &str,
    ) -> (
        Vec<(PathBuf, usize, &'static str, bool)>,
        Vec<(PathBuf, ErrorKind)>,
    ) {
        let fs = Filesystem::from(memory.clone());
        let mut entries = Vec::new();
        let mut errors = Vec::new();

        for entry in Walk::new(&fs, Path::new(root), |e| e.path() == Path::new(pruned)) {
            match entry {
                Ok(e) => {
                    let kind = kind(&e);
                    entries.push((e.path().to_owned(), e.depth(), kind, e.is_symlink()));
                }
                Err(e) => errors.push((e.path().to_owned(), e.io_error().kind())),
            }
        }

        entries.sort();
        (entries, errors)
    }

    fn entry(
        path: &str,
        depth: usize,
        kind: &'static str,
        is_symlink: bool,
    ) -> (PathBuf, usize, &'static str, bool) {
        (PathBuf::from(path), depth, kind, is_symlink)
    }

    #[test]
    fn directories_come_before_what_is_in_them() {
        let fs = Filesystem::from(memory(&["/in/a/b/1", "/in/a/2", "/in/c/3"]));
        let mut seen = Vec::<PathBuf>::new();

        for entry in Walk::new(&fs, Path::new("/in"), |_| false) {
            let entry = entry.unwrap();
            let parent = entry.path().parent().unwrap();
            assert!(entry.depth() == 0 || seen.iter().any(|path| path == parent));
            seen.push(entry.into_path());
        }

        assert_eq!(seen.len(), 7);
    }

    #[test]
    fn hidden_entries_are_skipped_below_the_root() {
        let memory = memory(&["/.in/a", "/.in/.b", "/.in/.c/d", "/.in/e/.f"]);
        let (entries, errors) = walk(&memory, "/.in", "");

        let expected = [
            entry("/.in", 0, "dir", false),
            entry("/.in/a", 1, "file", false),
            entry("/.in/e", 1, "dir", false),
        ];

        assert_eq!(entries, expected);
        assert_eq!(errors, []);
    }

    #[test]
    fn paths_start_with_the_root_as_given() {
        let memory = memory(&["/in/a/b"]);
        let (entries, errors) = walk(&memory, "/in/../in", "");

        let expected = [
            entry("/in/../in", 0, "dir", false),
            entry("/in/../in/a", 1, "dir", false),
            entry("/in/../in/a/b", 2, "file", false),
        ];

        assert_eq!(entries, expected);
        assert_eq!(errors, []);
    }

    #[test]
    fn pruned_directories_are_not_read() {
        let memory = memory(&["/in/a", "/in/out/b"]);

        // Only the root can be read.
        _ = memory.fail_reads(1, usize::MAX, ErrorKind::PermissionDenied);
        let (entries, errors) = walk(&memory, "/in", "/in/out");

        let expected = [
            entry("/in", 0, "dir", false),
            entry("/in/a", 1, "file", false),
        ];

        assert_eq!(entries, expected);
        assert_eq!(errors, []);
        assert!(!memory.fail_reads(0, 0, ErrorKind::PermissionDenied));
    }

    #[test]
    fn the_root_is_not_pruned() {
        let (entries, _) = walk(&memory(&["/in/a"]), "/in", "/in");
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn only_a_root_symlink_is_followed() {
        let memory = memory(&["/dir/a", "/file"]);
        memory.symlink("/dir", "/link").unwrap();
        memory.symlink("/file", "/file-link").unwrap();
        memory.symlink("/dir", "/dir/loop").unwrap();
        memory.symlink("/missing", "/dir/broken").unwrap();
        memory.symlink("/missing", "/broken").unwrap();

        let (entries, errors) = walk(&memory, "/link", "");

        let expected = [
            entry("/link", 0, "symlink", true),
            entry("/link/a", 1, "file", false),
            entry("/link/broken", 1, "symlink", true),
            entry("/link/loop", 1, "symlink", true),
        ];

        assert_eq!(entries, expected);
        assert_eq!(errors, []);

        for (root, is_symlink) in [("/file", false), ("/file-link", true)] {
            let (entries, errors) = walk(&memory, root, "");
            assert_eq!(entries, [entry(root, 0, "file", is_symlink)]);
            assert_eq!(errors, []);
        }

        let (entries, errors) = walk(&memory, "/broken", "");
        assert_eq!(entries, []);
        assert_eq!(errors, [(PathBuf::from("/broken"), ErrorKind::NotFound)]);
    }

    #[test]
    fn a_missing_root_is_an_error() {
        let (entries, errors) = walk(&memory(&[]), "/missing", "");
        assert_eq!(entries, []);
        assert_eq!(errors, [(PathBuf::from("/missing"), ErrorKind::NotFound)]);
    }

    #[test]
    fn an_unreadable_directory_does_not_end_the_walk() {
        let memory = memory(&["/in/a", "/in/locked/b", "/in/z"]);

        // Permissions are not enforced in memory. The root is read first.
        _ = memory.fail_reads(1, 1, ErrorKind::PermissionDenied);
        let (entries, errors) = walk(&memory, "/in", "");

        let expected = [
            entry("/in", 0, "dir", false),
            entry("/in/a", 1, "file", false),
            entry("/in/locked", 1, "dir", false),
            entry("/in/z", 1, "file", false),
        ];

        assert_eq!(entries, expected);

        let locked = PathBuf::from("/in/locked");
        assert_eq!(errors, [(locked, ErrorKind::PermissionDenied)]);
    }
}
