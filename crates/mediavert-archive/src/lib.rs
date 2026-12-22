//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/mediavert-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/mediavert)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/mediavert-archive.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/mediavert-archive)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-mediavert--archive-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/mediavert-archive)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-mediavert--archive-b7410e?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/mediavert/#/manual/)
//!
//! In-memory reading of `.zip`, `.rar` and `.7z` archives, used by
//! [bookvert](https://docs.rs/bookvert) and [audiovert](https://docs.rs/audiovert).

// `clippy.toml` can exempt tests from the other lints, but not from these.
#![cfg_attr(test, allow(clippy::arithmetic_side_effects, clippy::string_slice))]

mod _7z;
mod entry;
mod error;
mod rar;
mod zip;

use core::fmt;

use std::path::Path;

use relative_path::RelativePath;

pub use self::entry::{Entry, ReaderEntry};
pub use self::error::Error;

type Result<T, E = Error> = core::result::Result<T, E>;

/// Metadata about an entry in an archive.
pub struct ArchiveMetadata {
    /// The size in bytes of an entry in the archive.
    pub size: u64,
}

/// The type of an archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Archive {
    Zip,
    Rar,
    _7z,
}

impl Archive {
    /// Look up an archive type by file extension, ignoring ASCII case.
    #[inline]
    pub fn from_ext(ext: &str) -> Option<Self> {
        const EXTS: &[(&str, Archive)] = &[
            ("zip", Archive::Zip),
            ("cbz", Archive::Zip),
            ("rar", Archive::Rar),
            ("cbr", Archive::Rar),
            ("7z", Archive::_7z),
            ("cb7", Archive::_7z),
        ];

        EXTS.iter()
            .find(|(e, _)| e.eq_ignore_ascii_case(ext))
            .map(|&(_, a)| a)
    }
}

impl Archive {
    /// Enumerate an archive of the current type.
    ///
    /// Entries whose name could escape the directory they are extracted to
    /// (see [`is_safe`]) are passed to `skipped` instead of `sources`.
    pub fn enumerate(
        &self,
        path: &Path,
        sources: &mut dyn FnMut(&RelativePath, ArchiveMetadata) -> Result<()>,
        skipped: &mut dyn FnMut(&str),
    ) -> Result<()> {
        let mut filter = |name: &str, m: ArchiveMetadata| {
            if is_safe(name) {
                sources(RelativePath::new(name), m)
            } else {
                skipped(name);
                Ok(())
            }
        };

        let result = match self {
            Self::Rar => self::rar::enumerate(path, &mut filter),
            Self::Zip => self::zip::enumerate(path, &mut filter),
            Self::_7z => self::_7z::enumerate(path, &mut filter),
        };

        result.map_err(|e| e.with_path(path))
    }

    /// Extract the contents of a file inside the archive.
    pub fn contents(&self, archive_path: &Path, path: &RelativePath) -> Result<Option<Vec<u8>>> {
        if !is_safe(path.as_str()) {
            return Ok(None);
        }

        let result = match self {
            Archive::Rar => self::rar::contents(archive_path, path),
            Archive::Zip => self::zip::contents(archive_path, path),
            Archive::_7z => self::_7z::contents(archive_path, path),
        };

        result.map_err(|e| e.with_path(archive_path))
    }

    /// Read every entry of the archive.
    ///
    /// Entries with an unsafe name (see [`is_safe`]) have no path.
    pub fn read(
        &self,
        archive_path: &Path,
        reader: &mut dyn FnMut(&mut dyn Entry) -> Result<()>,
    ) -> Result<()> {
        struct SafeEntry<'a>(&'a mut dyn Entry);

        impl Entry for SafeEntry<'_> {
            fn path(&self) -> Option<&RelativePath> {
                self.0.path().filter(|p| is_safe(p.as_str()))
            }

            fn read_to_end(&mut self, out: &mut Vec<u8>) -> Result<()> {
                self.0.read_to_end(out)
            }
        }

        let reader = &mut |e: &mut dyn Entry| reader(&mut SafeEntry(e));

        let result = match self {
            Archive::Rar => self::rar::read(archive_path, reader),
            Archive::Zip => self::zip::read(archive_path, reader),
            Archive::_7z => self::_7z::read(archive_path, reader),
        };

        result.map_err(|e| e.with_path(archive_path))
    }
}

/// Test whether an archive entry name stays inside the directory it is
/// extracted to: it must not be absolute, start with a drive prefix or contain
/// a `..` segment. Both `/` and `\` count as separators, since archives
/// written on Windows may use either.
pub fn is_safe(name: &str) -> bool {
    if name.starts_with(['/', '\\']) {
        return false;
    }

    if let [drive, b':', ..] = name.as_bytes()
        && drive.is_ascii_alphabetic()
    {
        return false;
    }

    name.split(['/', '\\']).all(|s| s != "..")
}

impl fmt::Display for Archive {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Archive::Zip => write!(f, "zip"),
            Archive::Rar => write!(f, "rar"),
            Archive::_7z => write!(f, "7z"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Archive, is_safe};

    #[test]
    fn from_ext() {
        for (ext, a) in [
            ("zip", Archive::Zip),
            ("CBZ", Archive::Zip),
            ("Rar", Archive::Rar),
            ("cbr", Archive::Rar),
            ("7Z", Archive::_7z),
            ("cb7", Archive::_7z),
        ] {
            assert_eq!(Archive::from_ext(ext), Some(a), "{ext}");
        }

        assert_eq!(Archive::from_ext("txt"), None);
    }

    #[test]
    fn safe_names() {
        for name in [
            "",
            "a.jpg",
            "dir/a.jpg",
            "dir\\a.jpg",
            "a..b/c.jpg",
            "./a.jpg",
        ] {
            assert!(is_safe(name), "{name:?}");
        }

        for name in [
            "..",
            "../a.jpg",
            "dir/../../a.jpg",
            "dir\\..\\a.jpg",
            "/tmp/x/a.jpg",
            "\\a.jpg",
            "C:/a.jpg",
            "c:a.jpg",
        ] {
            assert!(!is_safe(name), "{name:?}");
        }
    }
}
