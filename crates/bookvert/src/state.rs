use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use archive::{Archive, Entry, ReaderEntry};
use relative_path::RelativePathBuf;
use terrarium::Filesystem;

use crate::error::{Context, Message, Result};

/// The state of a bookvert session.
#[derive(Default)]
pub struct State {
    /// The name of the series.
    pub name: Option<String>,
    /// The filesystem detected name of the series. These can be used to support
    /// an interactive session where you can for example pick names from a list.
    pub names: BTreeSet<String>,
    /// The detected volumes in the session.
    pub volumes: Vec<Volume>,
}

impl State {
    /// Count the number of volumes which have a picked book.
    #[inline]
    pub(crate) fn picked(&self) -> usize {
        self.volumes.iter().filter(|c| c.picked.is_some()).count()
    }
}

/// The state for a single volume.
pub struct Volume {
    /// The volume number.
    pub number: u32,
    /// The books in the volume.
    pub books: Vec<Rc<Book>>,
    /// The picked book.
    pub picked: Option<usize>,
}

impl Volume {
    /// Returns the selected book, if any.
    #[inline]
    pub fn selected(&self) -> Option<&Book> {
        Some(self.books.get(self.picked?)?.as_ref())
    }
}

/// Metadata about a page.
#[derive(Debug)]
pub struct PageMetadata {
    /// The size in bytes of a page.
    pub size: u64,
}

/// Data about a page.
#[derive(Debug)]
pub struct Page {
    /// The filesystem name of the page.
    pub path: RelativePathBuf,
    /// The filesystem metadata of the page.
    pub metadata: PageMetadata,
    /// The extension of the page.
    pub ext: &'static str,
}

/// The source of a book.
#[derive(Debug)]
pub struct BookSource {
    pub path: PathBuf,
    pub kind: BookSourceType,
}

/// The type of source for a book.
#[derive(Debug)]
pub enum BookSourceType {
    Directory,
    Archive(Archive),
}

/// Data about a book.
#[derive(Debug)]
pub struct Book {
    /// The directory where the book is located.
    pub source: BookSource,
    /// What patterns match and what is shown for the book, never empty.
    pub label: String,
    /// The name offered for the series, empty if the pages are directly in
    /// the given folder or at the root of an archive.
    pub name: String,
    /// The pages in the book.
    pub pages: Vec<Page>,
    /// The volume the book belongs to.
    pub number: Option<u32>,
    /// Every number in the name the volume was taken from.
    pub numbers: Vec<u32>,
}

impl Book {
    /// Returns a key for sorting books by name and directory.
    #[inline]
    pub fn key(&self) -> (&str, &Path) {
        (&self.name, &self.source.path)
    }

    /// Returns the total size of all pages in bytes.
    #[inline]
    pub fn bytes(&self) -> u64 {
        // An archive can claim any size for its entries.
        self.pages
            .iter()
            .fold(0, |n, page| n.saturating_add(page.metadata.size))
    }

    /// Get the raw contents of a page.
    pub fn read(
        &self,
        fs: &Filesystem,
        r: &mut dyn FnMut(&mut dyn Entry) -> Result<(), archive::Error>,
    ) -> Result<()> {
        match &self.source.kind {
            BookSourceType::Directory => {
                for page in &self.pages {
                    let path = page.path.to_path(&self.source.path);

                    let file = fs
                        .open(&path)
                        .with_context(|| Message::Opening(path.clone()))?;

                    let mut entry = ReaderEntry::new(&page.path, file);

                    if let Err(e) = r(&mut entry) {
                        return Err(e)
                            .with_context(|| Message::ReadingPages(self.source.path.clone()));
                    }
                }

                Ok(())
            }
            BookSourceType::Archive(archive) => archive
                .read(fs, &self.source.path, r)
                .with_context(|| Message::ReadingPages(self.source.path.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use archive::Archive;
    use relative_path::RelativePathBuf;

    use super::{Book, BookSource, BookSourceType, Page, PageMetadata};

    #[test]
    fn claimed_sizes_do_not_overflow() {
        let page = |size| Page {
            path: RelativePathBuf::from("1.jpg"),
            metadata: PageMetadata { size },
            ext: "jpg",
        };

        let book = Book {
            source: BookSource {
                path: "in.zip".into(),
                kind: BookSourceType::Archive(Archive::Zip),
            },
            label: "in".to_owned(),
            name: String::new(),
            pages: vec![page(u64::MAX), page(1)],
            number: None,
            numbers: Vec::new(),
        };

        assert_eq!(book.bytes(), u64::MAX);
    }
}
