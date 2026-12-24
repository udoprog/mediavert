use core::fmt::Write as _;

use std::borrow::Cow;
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use lofty::config::WriteOptions;
use lofty::error::{FileEncodingError, FileParseError};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::io::{Length, Truncate};
use lofty::picture::Picture;
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagExt, TagItem, TagType};
use terrarium::{File, Filesystem, OpenOptions};

use crate::config::{Db, Source};
use crate::error::{Context, Message, Result};
use crate::format::Format;

pub(crate) struct Parts {
    year: i16,
    artist: String,
    album: String,
    track: u32,
    title: String,
    media_type: Option<String>,
    set: Option<(u32, u32)>,
}

impl Parts {
    pub(crate) fn from_path(
        fs: &Filesystem,
        source: &Source,
        db: &Db,
        errors: &mut Vec<String>,
        tagged: &mut Option<Meta>,
    ) -> Result<Option<Self>> {
        let meta = tagged.insert(Meta::read(fs, source, db)?);

        let tags = by_preference(meta.file.tags(), meta.file.primary_tag_type());

        Ok(Self::from_tags(&tags, errors))
    }

    /// Read each part from the first of `tags` which has it.
    fn from_tags(tags: &[&Tag], errors: &mut Vec<String>) -> Option<Self> {
        if tags.is_empty() {
            errors.push("missing tags".to_string());
            return None;
        }

        /// A priority container.
        struct Prio<T> {
            /// Current value.
            value: Option<T>,
            /// Index of the tag and priority in it of the current value. Lower
            /// is better.
            prio: (usize, u32),
        }

        impl<T> Prio<T> {
            fn new() -> Self {
                Self {
                    value: None,
                    prio: (usize::MAX, u32::MAX),
                }
            }

            fn update(&mut self, new: Option<T>, prio: (usize, u32)) {
                if let Some(new) = new
                    && prio < self.prio
                {
                    self.value = Some(new);
                    self.prio = prio;
                }
            }
        }

        macro_rules! parse {
            (
                $(
                    $name:ident = $parse:ident {
                        $($key:ident = $priority:expr),* $(,)?
                    }
                ),* $(,)?
            ) => {
                $(let mut $name = Prio::new();)*

                for (index, tag) in tags.iter().enumerate() {
                    for item in tag.items() {
                        let value = item.value();

                        match item.key() {
                            $($(ItemKey::$key =>  {
                                $name.update($parse(value), (index, $priority));
                            })*)*
                            _ => {},
                        };
                    }
                }
            };
        }

        parse! {
            year = year_like {
                OriginalReleaseDate = 1,
                ReleaseDate = 2,
                Year = 3,
                RecordingDate = 4,
            },
            album = text {
                AlbumTitle = 1,
            },
            artist = text {
                AlbumArtist = 1,
                TrackArtist = 2,
            },
            title = text {
                TrackTitle = 1,
            },
            track = number {
                TrackNumber = 1,
            },
            media_type = text {
                OriginalMediaType = 1,
            },
            disc = pair {
                DiscNumber = 1,
            },
            disc_total = number {
                DiscTotal = 1,
            },
        }

        fn text(value: &ItemValue) -> Option<&str> {
            let s = value.text()?.trim();
            (!s.is_empty()).then_some(s)
        }

        fn year_like(value: &ItemValue) -> Option<i16> {
            parse_year(value.text()?)
        }

        fn pair(value: &ItemValue) -> Option<(u32, Option<u32>)> {
            parse_pair(value.text()?)
        }

        fn number(value: &ItemValue) -> Option<u32> {
            Some(pair(value)?.0)
        }

        if year.value.is_none() {
            errors.push("missing year".to_string());
        }

        if album.value.is_none() {
            errors.push("missing album".to_string());
        }

        if artist.value.is_none() {
            errors.push("missing artist".to_string());
        }

        if title.value.is_none() {
            errors.push("missing title".to_string());
        }

        if track.value.is_none() {
            errors.push("missing track number".to_string());
        }

        let set = match disc.value {
            Some((n, total)) => disc_total.value.or(total).map(|total| (n, total)),
            None => None,
        };

        Some(Self {
            year: year.value?,
            artist: artist.value?.to_owned(),
            album: album.value?.to_owned(),
            track: track.value?,
            title: title.value?.to_owned(),
            media_type: media_type.value.map(str::to_owned),
            set,
        })
    }

    /// Append parts to a buffer.
    pub(crate) fn append_to(&self, path: &mut PathBuf) {
        use core::fmt::Write;

        let mut s = String::new();

        macro_rules! s {
            ($($arg:tt)*) => {{
                s.clear();
                _ = write!(s, $($arg)*);
                s.as_str()
            }};
        }

        push_sanitized(path, s!("{}", self.artist));
        push_sanitized(path, s!("{} ({})", &self.album, self.year));

        if let Some((n, total)) = self.set
            && total > 1
        {
            s.clear();

            if let Some(media_type) = &self.media_type {
                s.push_str(media_type);
                s.push(' ');
            }

            _ = write!(s, "{n:02}");
            push_sanitized(path, &s);
        }

        push_sanitized(
            path,
            s!(
                "{} - {} - {:02} - {}",
                self.artist,
                self.album,
                self.track,
                &self.title
            ),
        );
    }
}

/// Order `tags` by which to read a value from first, starting with the primary
/// one. The ones which cut values short or only have a few come last.
fn by_preference(tags: &[Tag], primary: TagType) -> Vec<&Tag> {
    let mut tags = tags.iter().collect::<Vec<_>>();

    tags.sort_by_key(|tag| match tag.tag_type() {
        ty if ty == primary => 0,
        TagType::Lyrics3v2 => 2,
        TagType::Id3v1 => 3,
        TagType::Lyrics3 => 4,
        _ => 1,
    });

    tags
}

/// Parse the year which a full or partial date starts with.
fn parse_year(s: &str) -> Option<i16> {
    let s = s.trim();

    // This includes dates without separators, like `20080501`.
    if let Ok(date) = s.parse::<Date>() {
        return Some(date.year());
    }

    let (year, rest) = s.split_at_checked(4)?;

    if !year.bytes().all(|b| b.is_ascii_digit())
        || !(rest.is_empty() || rest.starts_with(['-', '/', '.', ' ', 'T']))
    {
        return None;
    }

    year.parse().ok()
}

/// Parse a number which might be followed by a total, like `1/12`.
fn parse_pair(s: &str) -> Option<(u32, Option<u32>)> {
    let (number, total) = match s.split_once('/') {
        Some((number, total)) => (number, total.trim().parse().ok()),
        None => (s, None),
    };

    Some((number.trim().parse().ok()?, total))
}

fn push_sanitized(path: &mut PathBuf, s: &str) {
    path.push(sanitize(s).as_ref());
}

/// Longest path component produced, in bytes. NAME_MAX is 255 on common
/// filesystems; the rest leaves room for the output and partial extensions
/// added to the file name.
const MAX_COMPONENT_LEN: usize = 255 - 32;

/// Sanitize a tag-derived string into a single, normal path component.
fn sanitize(s: &str) -> Cow<'_, str> {
    let mut s = sanitize_chars(s);

    if s.chars().any(char::is_control) {
        s = Cow::Owned(
            s.chars()
                .filter_map(|c| match c {
                    c if c.is_control() && c.is_whitespace() => Some(' '),
                    c if c.is_control() => None,
                    c => Some(c),
                })
                .collect(),
        );
    }

    if s.len() > MAX_COMPONENT_LEN {
        let mut short = s.into_owned();

        while short.len() > MAX_COMPONENT_LEN {
            short.pop();
        }

        s = Cow::Owned(short);
    }

    let trimmed = s.trim_end();

    if trimmed.len() != s.len() {
        s = Cow::Owned(trimmed.to_owned());
    }

    // Would otherwise be dropped or become a parent directory by
    // `PathBuf::push`.
    if matches!(s.as_ref(), "" | "." | "..") {
        return Cow::Borrowed("_");
    }

    s
}

fn sanitize_chars(s: &str) -> Cow<'_, str> {
    fn map(c: char) -> Option<&'static str> {
        match c {
            '\\' => Some("+"),
            '/' => Some("+"),
            '<' => Some(""),
            '>' => Some(""),
            '?' => Some(""),
            '*' => Some("-"),
            '|' => Some(""),
            '"' => Some(""),
            _ => None,
        }
    }

    if !s.contains(|c| c == ':' || map(c).is_some()) {
        return Cow::Borrowed(s);
    }

    let mut out = String::new();
    // Whitespace is only collapsed from the first replaced character on.
    let mut replaced = false;
    let mut last_whitespace = false;
    let mut it = s.chars();

    while let Some(c) = it.next() {
        match c {
            ':' => {
                replaced = true;

                if it.clone().next().is_some_and(|c| c.is_whitespace()) {
                    out.push_str(" - ");
                    it.next();
                } else {
                    out.push('-');
                }
            }
            c => {
                if let Some(repl) = map(c) {
                    replaced = true;
                    out.push_str(repl);
                    continue;
                }

                if last_whitespace && c.is_whitespace() {
                    continue;
                }

                out.push(c);
                last_whitespace = replaced && c.is_whitespace();
            }
        }
    }

    Cow::Owned(out)
}

pub(super) struct Meta {
    pub(super) file: TaggedFile,
}

impl Meta {
    pub(crate) fn read(fs: &Filesystem, source: &Source, db: &Db) -> Result<Self> {
        let file = match source {
            Source::File { file } => {
                let path = db.file(*file)?;
                probe(fs, path)
                    .and_then(Probe::read)
                    .with_context(|| Message::ReadingAudio(path.to_path_buf()))?
            }
            Source::Archive { archive, path } => {
                let contents = db.archive_contents(fs, *archive, path)?;
                let mut probe = Probe::new(Cursor::new(contents));

                if let Some(file_type) = db.ext(source)?.and_then(FileType::from_ext) {
                    probe = probe.set_file_type(file_type);
                }

                probe
                    .read()
                    .with_context(|| Message::ReadingAudioInArchive(path.clone()))?
            }
        };

        Ok(Self { file })
    }

    /// Get the total number of tags.
    pub(crate) fn len(&self) -> u32 {
        self.file.tags().iter().map(|tag| tag.item_count()).sum()
    }

    /// Write the tags as indented lines to `out`, each line starting with
    /// `indent`.
    pub(crate) fn dump(&self, out: &mut String, indent: &str) {
        for tag in self.file.tags() {
            _ = writeln!(out, "{indent}tag: {}", repr_tag_type(tag.tag_type()));

            for item in tag.items() {
                dump_tag_item(out, indent, item);
            }
        }
    }

    pub(crate) fn tag_file(&self, fs: &Filesystem, to: Format, path: &Path) -> Result<()> {
        let Some(source_tag) = tag_to_copy(self.file.tags(), self.file.primary_tag_type()) else {
            return Ok(());
        };

        let mut existing = open(fs, to, path)?;
        let tag = copy_tag(source_tag, existing.primary_tag_type());
        existing.clear();
        existing.insert_tag(tag);
        save(fs, &existing, path)
    }

    /// The pictures of the first tag which has any.
    pub(crate) fn pictures(&self) -> &[Picture] {
        by_preference(self.file.tags(), self.file.primary_tag_type())
            .into_iter()
            .map(Tag::pictures)
            .find(|pictures| !pictures.is_empty())
            .unwrap_or_default()
    }
}

/// Add `pictures` to the tags which the converted file at `path` already has.
pub(crate) fn add_pictures(
    fs: &Filesystem,
    to: Format,
    path: &Path,
    pictures: &[Picture],
) -> Result<()> {
    let mut file = open(fs, to, path)?;
    let tag_type = file.primary_tag_type();
    let mut tag = file.remove(tag_type).unwrap_or_else(|| Tag::new(tag_type));

    for picture in pictures {
        tag.push_picture(picture.clone());
    }

    file.clear();
    file.insert_tag(tag);
    save(fs, &file, path)
}

/// Like [`Probe::open`], which only opens what is on the real disk.
fn probe(fs: &Filesystem, path: &Path) -> Result<Probe<BufReader<File>>, FileParseError> {
    let probe = Probe::new(BufReader::new(fs.open(path)?));

    Ok(match FileType::from_path(path) {
        Some(file_type) => probe.set_file_type(file_type),
        None => probe,
    })
}

fn open(fs: &Filesystem, format: Format, path: &Path) -> Result<TaggedFile> {
    probe(fs, path)
        .with_context(|| Message::OpeningAudio(path.to_owned()))?
        .set_file_type(format_file_type(format))
        .read()
        .with_context(|| Message::OpeningAudio(path.to_owned()))
}

fn save(fs: &Filesystem, file: &TaggedFile, path: &Path) -> Result<()> {
    let mut options = WriteOptions::default();
    options.use_id3v23(true);

    fs.open_with(path, OpenOptions::new().read(true).write(true))
        .map_err(FileEncodingError::from)
        .and_then(|to| file.save_to(&mut TagFile { file: to }, options))
        .with_context(|| Message::SavingTags(path.to_owned()))
}

/// A file which lofty can save tags to.
struct TagFile {
    file: File,
}

impl Read for TagFile {
    #[inline]
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Write for TagFile {
    #[inline]
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file.write(buf)
    }

    #[inline]
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for TagFile {
    #[inline]
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

impl Truncate for TagFile {
    #[inline]
    fn truncate(&mut self, new_len: u64) -> io::Result<()> {
        self.file.set_len(new_len)
    }
}

impl Length for TagFile {
    #[inline]
    fn len(&self) -> io::Result<u64> {
        Ok(self.file.metadata()?.len())
    }
}

/// Copy `source` to a tag of type `to`, without the items which `to` has no key for.
fn copy_tag(source: &Tag, to: TagType) -> Tag {
    if source.tag_type() == to {
        return source.clone();
    }

    let mut tag = Tag::new(to);

    for item in source.items() {
        let total_key = match item.key() {
            ItemKey::TrackNumber => ItemKey::TrackTotal,
            ItemKey::DiscNumber => ItemKey::DiscTotal,
            key => {
                if !tag.push(item.clone())
                    && let Some(other) = fallback_key(key)
                    && source.get(other).is_none()
                    && let Some(value) = fallback_value(other, item.value())
                {
                    tag.push(TagItem::new(other, value));
                }

                continue;
            }
        };

        // Numbers are only written to ID3v2 if they are nothing but a number.
        let Some(text) = item.value().text() else {
            continue;
        };

        let (number, total) = match text.split_once('/') {
            Some((number, total)) => (number, Some(total)),
            None => (text, None),
        };

        let mut push = |key, value: &str| {
            tag.push(TagItem::new(key, ItemValue::Text(value.trim().to_owned())));
        };

        push(item.key(), number);

        if let Some(total) = total
            && source.get(total_key).is_none()
        {
            push(total_key, total);
        }
    }

    for picture in source.pictures() {
        tag.push_picture(picture.clone());
    }

    tag
}

/// The key to use instead of `key` in a type of tag which has no such key.
fn fallback_key(key: ItemKey) -> Option<ItemKey> {
    match key {
        // Not every type of tag has a year of its own.
        ItemKey::Year => Some(ItemKey::RecordingDate),
        // ID3v2 has comments but no descriptions, which is what a comment is
        // commonly called in Vorbis comments.
        ItemKey::Description => Some(ItemKey::Comment),
        // ID3v2 only has a BPM in whole numbers, which Vorbis comments lack.
        ItemKey::Bpm => Some(ItemKey::IntegerBpm),
        ItemKey::IntegerBpm => Some(ItemKey::Bpm),
        // Any time stamps are kept, since losing them is worse than showing
        // them.
        ItemKey::Lyrics => Some(ItemKey::UnsyncLyrics),
        _ => None,
    }
}

/// Convert `value` to what `key` holds.
fn fallback_value(key: ItemKey, value: &ItemValue) -> Option<ItemValue> {
    if key != ItemKey::IntegerBpm {
        return Some(value.clone());
    }

    let bpm = value.text()?.trim().parse::<f64>().ok()?.round();
    (bpm.is_finite() && bpm >= 1.0).then(|| ItemValue::Text(format!("{bpm:.0}")))
}

/// Pick the tag to copy to a converted file.
fn tag_to_copy(tags: &[Tag], primary: TagType) -> Option<&Tag> {
    by_preference(tags, primary)
        .into_iter()
        .find(|tag| !tag.is_empty())
}

fn dump_tag_item(out: &mut String, indent: &str, item: &TagItem) {
    _ = writeln!(out, "{indent}  {:?}:", item.key());

    _ = match item.value() {
        ItemValue::Text(text) => writeln!(out, "{indent}    text: {text:?}"),
        ItemValue::Locator(link) => writeln!(out, "{indent}    link: {link:?}"),
        ItemValue::Binary(data) => writeln!(out, "{indent}    binary: {} bytes", data.len()),
    };
}

fn format_file_type(format: Format) -> FileType {
    match format {
        Format::Aac => FileType::Aac,
        Format::Flac => FileType::Flac,
        Format::Mp3 => FileType::Mpeg,
        Format::Ogg => FileType::Vorbis,
        Format::Wav => FileType::Wav,
    }
}

fn repr_tag_type(ty: TagType) -> &'static str {
    match ty {
        TagType::Ape => "APE",
        TagType::Id3v1 => "ID3v1",
        TagType::Id3v2 => "ID3v2",
        TagType::Mp4Ilst => "MP4 ilst",
        TagType::VorbisComments => "Vorbis Comments",
        TagType::RiffInfo => "RIFF INFO",
        TagType::AiffText => "AIFF TEXT",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Component, Path, PathBuf};

    use lofty::file::TaggedFileExt;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};
    use terrarium::{Filesystem, Memory};

    use crate::config::{Db, Source};
    use crate::format::Format;

    use super::{
        MAX_COMPONENT_LEN, Meta, Parts, add_pictures, by_preference, copy_tag, open, parse_pair,
        parse_year, push_sanitized, sanitize, save, tag_to_copy,
    };

    fn tag(ty: TagType, items: &[(ItemKey, &str)]) -> Tag {
        let mut tag = Tag::new(ty);

        for &(key, value) in items {
            assert!(tag.insert_text(key, value.to_owned()), "{key:?}");
        }

        tag
    }

    /// The path made from `tags`, or what is missing.
    fn path(tags: &[Tag], primary: TagType) -> Result<PathBuf, Vec<String>> {
        let mut errors = Vec::new();

        let Some(parts) = Parts::from_tags(&by_preference(tags, primary), &mut errors) else {
            return Err(errors);
        };

        assert!(errors.is_empty(), "{errors:?}");
        let mut path = PathBuf::new();
        parts.append_to(&mut path);
        Ok(path)
    }

    /// A wav file without tags, of a moment of silence.
    fn wav() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend(196u32.to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(8000u32.to_le_bytes());
        out.extend(16000u32.to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend(160u32.to_le_bytes());
        out.extend([0; 160]);
        out
    }

    #[test]
    fn tags_are_written_and_read_in_memory() {
        let memory = Memory::new();
        memory.put("/a.wav", &wav()).unwrap();
        memory.put("/b.wav", &wav()).unwrap();
        let fs = Filesystem::from(memory);

        let mut db = Db::new();

        let mut read = |path: &str| {
            let file = db.push_file(PathBuf::from(path));
            Meta::read(&fs, &Source::File { file }, &db).unwrap()
        };

        assert_eq!(read("/a.wav").len(), 0);

        let picture = Picture::unchecked(vec![1; 1000])
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build();

        let path = Path::new("/a.wav");
        let mut file = open(&fs, Format::Wav, path).unwrap();
        file.insert_tag(tag(TagType::Id3v2, &[(ItemKey::TrackTitle, "Title")]));
        save(&fs, &file, path).unwrap();
        add_pictures(&fs, Format::Wav, path, &[picture]).unwrap();

        let tagged = read("/a.wav");
        assert_eq!(tagged.pictures().len(), 1);

        tagged
            .tag_file(&fs, Format::Wav, Path::new("/b.wav"))
            .unwrap();

        let copied = read("/b.wav");
        assert_eq!(copied.pictures().len(), 1);

        let title = copied.file.tags()[0].get_string(ItemKey::TrackTitle);
        assert_eq!(title, Some("Title"));
    }

    #[test]
    fn years() {
        for s in [
            "2008",
            " 2008 ",
            "2008-05",
            "2008-05-01",
            "2008-05-01T07:00:00Z",
            "2008/05/01",
            "2008.05.01",
            "2008 05",
            "2008T",
            "20080501",
        ] {
            assert_eq!(parse_year(s), Some(2008), "{s:?}");
        }

        for s in [
            "", "-", "208", "20081", "2008a", "200é", "05-2008", "May 2008", "-2008", "+200",
        ] {
            assert_eq!(parse_year(s), None, "{s:?}");
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(parse_pair("1"), Some((1, None)));
        assert_eq!(parse_pair(" 1"), Some((1, None)));
        assert_eq!(parse_pair("01 "), Some((1, None)));
        assert_eq!(parse_pair("1/12"), Some((1, Some(12))));
        assert_eq!(parse_pair(" 1 / 12 "), Some((1, Some(12))));
        assert_eq!(parse_pair("1/"), Some((1, None)));

        for s in ["", " ", "/12", "A1", "1 2", "-1"] {
            assert_eq!(parse_pair(s), None, "{s:?}");
        }
    }

    #[test]
    fn tags_which_are_not_primary_are_read() {
        let info = tag(
            TagType::RiffInfo,
            &[
                (ItemKey::TrackTitle, "Title"),
                (ItemKey::TrackArtist, "Artist"),
                (ItemKey::AlbumTitle, "Album"),
                (ItemKey::TrackNumber, "1/12"),
                (ItemKey::RecordingDate, "2008-05"),
            ],
        );

        assert_eq!(
            path(&[info], TagType::Id3v2),
            Ok(PathBuf::from(
                "Artist/Album (2008)/Artist - Album - 01 - Title"
            ))
        );

        assert_eq!(path(&[], TagType::Id3v2), Err(vec!["missing tags".into()]));
    }

    #[test]
    fn primary_tag_is_completed_by_the_others() {
        let id3v1 = tag(
            TagType::Id3v1,
            &[
                (ItemKey::TrackTitle, "Cut sho"),
                (ItemKey::AlbumTitle, "Cut sho"),
                (ItemKey::TrackArtist, "Cut sho"),
                (ItemKey::TrackNumber, "3"),
            ],
        );

        let ape = tag(
            TagType::Ape,
            &[
                // A better kind of artist than the primary tag has.
                (ItemKey::AlbumArtist, "Other artist"),
                (ItemKey::AlbumTitle, "Album"),
                (ItemKey::RecordingDate, "2001"),
            ],
        );

        let id3v2 = tag(
            TagType::Id3v2,
            &[
                (ItemKey::TrackTitle, "Title"),
                (ItemKey::TrackArtist, "Artist"),
                (ItemKey::AlbumTitle, " "),
                (ItemKey::RecordingDate, "unknown"),
            ],
        );

        assert_eq!(
            path(&[id3v1, ape, id3v2.clone()], TagType::Id3v2),
            Ok(PathBuf::from(
                "Artist/Album (2001)/Artist - Album - 03 - Title"
            ))
        );

        assert_eq!(
            path(&[id3v2], TagType::Id3v2),
            Err(vec![
                "missing year".into(),
                "missing album".into(),
                "missing track number".into()
            ])
        );
    }

    #[test]
    fn discs() {
        for (number, total, expected) in [
            (" 1 ", Some(" 2 "), true),
            ("1 / 2", None, true),
            ("1", Some("1"), false),
            ("1", None, false),
        ] {
            let mut tag = tag(
                TagType::VorbisComments,
                &[
                    (ItemKey::TrackTitle, "Title"),
                    (ItemKey::TrackArtist, "Artist"),
                    (ItemKey::AlbumTitle, "Album"),
                    (ItemKey::TrackNumber, " 1"),
                    (ItemKey::RecordingDate, "2008"),
                    (ItemKey::DiscNumber, number),
                ],
            );

            if let Some(total) = total {
                tag.insert_text(ItemKey::DiscTotal, total.to_owned());
            }

            let path = path(&[tag], TagType::VorbisComments).unwrap();
            assert_eq!(path.components().count(), if expected { 4 } else { 3 });
            assert_eq!(path.starts_with("Artist/Album (2008)/01"), expected);
        }
    }

    #[test]
    fn tag_which_is_there_is_copied() {
        let title = &[(ItemKey::TrackTitle, "Title")];

        let tags = [
            tag(TagType::Id3v1, title),
            tag(TagType::Ape, title),
            tag(TagType::Id3v2, title),
        ];

        let copied = |tags| tag_to_copy(tags, TagType::Id3v2).map(Tag::tag_type);
        assert_eq!(copied(&tags), Some(TagType::Id3v2));
        assert_eq!(copied(&tags[..2]), Some(TagType::Ape));
        assert_eq!(copied(&tags[..1]), Some(TagType::Id3v1));
        assert_eq!(copied(&[]), None);

        let tags = [tag(TagType::RiffInfo, title), Tag::new(TagType::Id3v2)];
        assert_eq!(copied(&tags), Some(TagType::RiffInfo));
    }

    #[test]
    fn everything_in_a_tag_is_copied() {
        let mut flac = tag(
            TagType::VorbisComments,
            &[
                (ItemKey::TrackTitle, "Title"),
                (ItemKey::TrackNumber, " 1/12"),
                (ItemKey::DiscNumber, "1/3"),
                (ItemKey::DiscTotal, "2"),
                (ItemKey::Year, "2008"),
            ],
        );

        for genre in ["Rock", "Pop"] {
            flac.push(TagItem::new(
                ItemKey::Genre,
                ItemValue::Text(genre.to_owned()),
            ));
        }

        for ty in [PictureType::CoverFront, PictureType::CoverBack] {
            flac.push_picture(
                Picture::unchecked(vec![1, 2, 3])
                    .pic_type(ty)
                    .mime_type(MimeType::Png)
                    .build(),
            );
        }

        for to in [TagType::Id3v2, TagType::VorbisComments] {
            let copy = copy_tag(&flac, to);
            assert_eq!(copy.tag_type(), to);
            assert_eq!(copy.pictures(), flac.pictures());
            assert_eq!(copy.get_string(ItemKey::TrackTitle), Some("Title"));

            let genres = copy.get_strings(ItemKey::Genre).collect::<Vec<_>>();
            assert_eq!(genres, ["Rock", "Pop"]);
        }

        let id3v2 = copy_tag(&flac, TagType::Id3v2);

        for (key, value) in [
            (ItemKey::TrackNumber, "1"),
            (ItemKey::TrackTotal, "12"),
            (ItemKey::DiscNumber, "1"),
            (ItemKey::DiscTotal, "2"),
            (ItemKey::RecordingDate, "2008"),
        ] {
            assert_eq!(id3v2.get_strings(key).collect::<Vec<_>>(), [value]);
        }
    }

    #[test]
    fn description_is_copied_as_comment() {
        let flac = tag(
            TagType::VorbisComments,
            &[(ItemKey::Description, "Description")],
        );

        let id3v2 = copy_tag(&flac, TagType::Id3v2);
        assert_eq!(id3v2.get_string(ItemKey::Comment), Some("Description"));

        for items in [
            [
                (ItemKey::Description, "Description"),
                (ItemKey::Comment, "Comment"),
            ],
            [
                (ItemKey::Comment, "Comment"),
                (ItemKey::Description, "Description"),
            ],
        ] {
            let flac = tag(TagType::VorbisComments, &items);
            let id3v2 = copy_tag(&flac, TagType::Id3v2);
            let comments = id3v2.get_strings(ItemKey::Comment).collect::<Vec<_>>();
            assert_eq!(comments, ["Comment"]);
        }

        let vorbis = copy_tag(&flac, TagType::VorbisComments);
        assert_eq!(vorbis.get_string(ItemKey::Description), Some("Description"));
        assert_eq!(vorbis.get_string(ItemKey::Comment), None);
    }

    #[test]
    fn bpm_is_copied_under_the_key_of_the_target() {
        let copy = |from, key, value, to| copy_tag(&tag(from, &[(key, value)]), to);

        for (value, expected) in [
            ("128", Some("128")),
            ("127.6", Some("128")),
            (" 90.2 ", Some("90")),
            ("fast", None),
            ("NaN", None),
            ("inf", None),
            ("0", None),
            ("-128", None),
        ] {
            let id3v2 = copy(TagType::VorbisComments, ItemKey::Bpm, value, TagType::Id3v2);
            assert_eq!(id3v2.get_string(ItemKey::IntegerBpm), expected, "{value:?}");
        }

        let vorbis = copy(
            TagType::Id3v2,
            ItemKey::IntegerBpm,
            "128",
            TagType::VorbisComments,
        );
        assert_eq!(vorbis.get_string(ItemKey::Bpm), Some("128"));
    }

    #[test]
    fn lyrics_are_copied_as_unsynchronized_lyrics() {
        let text = "[00:01.00]First line\n[00:02.00]Second line";
        let flac = tag(TagType::VorbisComments, &[(ItemKey::Lyrics, text)]);

        let id3v2 = copy_tag(&flac, TagType::Id3v2);
        assert_eq!(id3v2.get_string(ItemKey::UnsyncLyrics), Some(text));
    }

    #[test]
    fn value_under_the_fallback_key_wins() {
        for (key, other, to) in [
            (ItemKey::Bpm, ItemKey::IntegerBpm, TagType::Id3v2),
            (ItemKey::IntegerBpm, ItemKey::Bpm, TagType::VorbisComments),
            (ItemKey::Lyrics, ItemKey::UnsyncLyrics, TagType::Id3v2),
        ] {
            // A tag of the source type doesn't necessarily accept both keys.
            let mut source = Tag::new(if to == TagType::Id3v2 {
                TagType::VorbisComments
            } else {
                TagType::Id3v2
            });

            for (key, value) in [(key, "100"), (other, "200")] {
                source.push_unchecked(TagItem::new(key, ItemValue::Text(value.to_owned())));
            }

            let copy = copy_tag(&source, to);
            let values = copy.get_strings(other).collect::<Vec<_>>();
            assert_eq!(values, ["200"], "{key:?}");
        }
    }

    #[test]
    fn unchanged() {
        assert_eq!(sanitize("Nine Inch Nails"), "Nine Inch Nails");
        assert_eq!(sanitize("R.E.M."), "R.E.M.");
        assert_eq!(sanitize(".hack"), ".hack");
        assert_eq!(sanitize("Ghosts I–IV (2008)"), "Ghosts I–IV (2008)");
    }

    #[test]
    fn special_characters() {
        assert_eq!(sanitize("AC/DC"), "AC+DC");
        assert_eq!(sanitize("Title: Subtitle"), "Title - Subtitle");
        assert_eq!(sanitize("a:b"), "a-b");
        assert_eq!(sanitize("What?  Why*"), "What Why-");
        assert_eq!(sanitize("a  b ? c  é"), "a  b  c é");
    }

    #[test]
    fn dot_components() {
        assert_eq!(sanitize(""), "_");
        assert_eq!(sanitize("."), "_");
        assert_eq!(sanitize(".."), "_");
        assert_eq!(sanitize(".. "), "_");
        assert_eq!(sanitize("/"), "+");
        assert_eq!(sanitize("?"), "_");
        assert_eq!(sanitize("\0"), "_");

        let mut path = PathBuf::from("out");

        for s in ["..", ".", "", "..\t", "\0"] {
            push_sanitized(&mut path, s);
        }

        assert!(path.components().all(|c| matches!(c, Component::Normal(_))));
        assert_eq!(path, PathBuf::from("out/_/_/_/_/_"));
    }

    #[test]
    fn control_characters() {
        assert_eq!(sanitize("a\0b"), "ab");
        assert_eq!(sanitize("a\tb\nc"), "a b c");
        assert_eq!(sanitize("a\u{1b}[31mb"), "a[31mb");
    }

    #[test]
    fn trailing_whitespace() {
        assert_eq!(sanitize("Artist "), "Artist");
        assert_eq!(sanitize("Artist\t"), "Artist");
    }

    #[test]
    fn truncation() {
        let long = "x".repeat(300);
        assert_eq!(sanitize(&long).len(), MAX_COMPONENT_LEN);

        // Multi-byte characters are cut on a character boundary.
        let long = "ö".repeat(200);
        let out = sanitize(&long);
        assert!(out.len() <= MAX_COMPONENT_LEN);
        assert!(out.chars().all(|c| c == 'ö'));

        let long = format!("{}  y", "x".repeat(MAX_COMPONENT_LEN - 1));
        assert_eq!(sanitize(&long), "x".repeat(MAX_COMPONENT_LEN - 1));
    }
}
