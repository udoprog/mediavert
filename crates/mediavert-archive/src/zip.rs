use std::io::Read;
use std::path::Path;

use relative_path::RelativePath;
use terrarium_core::{File, Filesystem};
use zip::ZipArchive;
use zip::read::ZipFile;

use crate::error::{Error, Kind};
use crate::{ArchiveMetadata, Entry};

type Result<T> = core::result::Result<T, Error>;

pub(super) fn enumerate(
    fs: &Filesystem,
    archive_path: &Path,
    sources: &mut dyn FnMut(&str, ArchiveMetadata) -> Result<()>,
) -> Result<()> {
    let reader = fs.open(archive_path).map_err(Kind::Open)?;
    let mut archive = ZipArchive::new(reader).map_err(Kind::ZipOpen)?;

    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|e| Kind::ZipByIndex(e, i))?;

        let name = file.name().map_err(|e| Kind::ZipByIndex(e, i))?;
        let m = ArchiveMetadata { size: file.size() };

        sources(&name, m)?;
    }

    Ok(())
}

pub(super) fn contents(
    fs: &Filesystem,
    archive_path: &Path,
    path: &RelativePath,
) -> Result<Option<Vec<u8>>> {
    let reader = fs.open(archive_path).map_err(Kind::Open)?;
    let mut archive = ZipArchive::new(reader).map_err(Kind::ZipOpen)?;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| Kind::ZipByIndex(e, i))?;

        if file.name().map_err(|e| Kind::ZipByIndex(e, i))? != path.as_str() {
            continue;
        }

        let mut contents = Vec::new();
        file.read_to_end(&mut contents)
            .map_err(Kind::ReadContents)?;
        return Ok(Some(contents));
    }

    Ok(None)
}

pub(super) fn read(
    fs: &Filesystem,
    archive_path: &Path,
    reader: &mut dyn FnMut(&mut dyn Entry) -> Result<()>,
) -> Result<()> {
    struct ZipEntry<'a> {
        name: String,
        file: ZipFile<'a, File>,
    }

    impl Entry for ZipEntry<'_> {
        fn path(&self) -> Option<&RelativePath> {
            Some(RelativePath::new(&self.name))
        }

        fn read_to_end(&mut self, out: &mut Vec<u8>) -> Result<()> {
            self.file.read_to_end(out).map_err(Kind::ReadContents)?;
            Ok(())
        }
    }

    let file = fs.open(archive_path).map_err(Kind::Open)?;
    let mut archive = ZipArchive::new(file).map_err(Kind::ZipOpen)?;

    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|e| Kind::ZipByIndex(e, i))?;
        let name = file
            .name()
            .map_err(|e| Kind::ZipByIndex(e, i))?
            .into_owned();
        let mut entry = ZipEntry { name, file };
        reader(&mut entry)?;
    }

    Ok(())
}
