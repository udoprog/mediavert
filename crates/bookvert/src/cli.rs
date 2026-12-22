use core::cmp::Ordering;
use core::fmt::{self, Write as _};
use core::mem;
use core::str::FromStr;

use std::borrow::Cow;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use archive::Archive;
use clap::Parser;
use fanfare::{Diagnostic, List, Scope, Text};
use ignore::WalkBuilder;
use language_tags::LanguageTag;
use regex::Regex;
use relative_path::{RelativePath, RelativePathBuf};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::error::{Context, Error, Message, Result};
use crate::state::{BookSource, BookSourceType, PageMetadata};
use crate::{App, Book, Page, State, Volume};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum BookLocation {
    /// A book in a directory.
    Directory { dir: PathBuf },
    /// A book inside of an archive.
    Archive {
        path: PathBuf,
        archive: Archive,
        dir: RelativePathBuf,
    },
}

/// A tool to perform batch conversion of books.
#[derive(Parser)]
pub struct Bookvert {
    /// Output directory to write to.
    #[arg(long, default_value = ".")]
    out: PathBuf,
    /// Name of the series, which the output files are named after. If only one
    /// name is found among the books it is used, otherwise this has to be
    /// given or picked interactively.
    #[arg(long)]
    name: Option<String>,
    /// When there are more than one book, specify a predicate for how to pick.
    ///
    /// Format: [from=]to, where several predicates can be separated by
    /// commas. Predicates with a from are tried before those without.
    ///
    /// The from is a book number, a range or a /regex/. A range is n..m
    /// (exclusive), n..=m (inclusive), n.. (open-ended), ..m, ..=m or ..
    /// (all), and must be followed by =to. With a /regex/, to picks among
    /// the books whose name matches it.
    ///
    /// The to target can be first, last, most-pages, largest, smallest, a
    /// zero-based index, or a regular expression picking the first book
    /// whose name matches. Write a regular expression as /regex/ if it
    /// contains ',' or '='.
    ///
    /// The name of a book is its folder relative to the given path, or the
    /// folder's own name if it was given directly. In an archive it is the
    /// archive's name without its extension, followed by /folder for pages
    /// in a folder inside of it.
    ///
    /// Examples:
    /// - -p most-pages picks the match with the most pages for all books.
    /// - -p 3=first picks the first match for book number 3.
    /// - -p 3=1 picks the second match for book number 3.
    /// - -p 1..=5=most-pages picks the match with the most pages for books 1
    ///   through 5.
    /// - -p fix or -p /fix/ picks the first book whose name contains fix.
    /// - -p /fix/=last picks the last book whose name contains fix.
    #[arg(long, short = 'p', verbatim_doc_comment)]
    pick: Vec<String>,
    /// Overwrite existing files.
    #[arg(long, short = 'f')]
    force: bool,
    /// Non-interactive mode: errors out if a choice is required.
    #[arg(long, short = 'n')]
    non_interactive: bool,
    /// Perform a trial run with no changes made.
    #[arg(long)]
    dry_run: bool,
    /// Only include books matching the given pattern.
    ///
    /// If no include is specified, all found books are matched.
    ///
    /// A pattern might match a single book number, a range of book numbers
    /// (1..10, ..=10, ..), a regular expression (/pattern/), or full to match
    /// all books, anything else is assumed to be a regular expression.
    ///
    /// Regular expressions match the name of a book, see --pick.
    #[arg(long, short = 'i')]
    include: Vec<Pat>,
    /// Exclude found books matching the given pattern.
    ///
    /// A pattern might match a single book number, a range of book numbers
    /// (1..10, ..=10, ..), a regular expression (/pattern/), or full to match
    /// all books, anything else is assumed to be a regular expression.
    ///
    /// Regular expressions match the name of a book, see --pick.
    #[arg(long, short = 'e')]
    exclude: Vec<Pat>,
    /// Series for ComicInfo.xml metadata.
    #[arg(long)]
    series: Option<String>,
    /// Writer / Author for ComicInfo.xml metadata.
    #[arg(long, alias = "writer")]
    author: Option<String>,
    /// Penciller for ComicInfo.xml metadata.
    #[arg(long, alias = "penciller")]
    artist: Option<String>,
    /// Publisher for ComicInfo.xml metadata.
    #[arg(long)]
    publisher: Option<String>,
    /// Genre for ComicInfo.xml metadata (comma-separated).
    #[arg(long)]
    genre: Option<String>,
    /// Language ISO code for ComicInfo.xml metadata (e.g., "en", "ja").
    #[arg(long)]
    language: Option<LanguageTag>,
    /// Manga reading direction: "Yes", "No", or "YesAndRightToLeft".
    #[arg(long)]
    manga: Option<Manga>,
    /// Summary/description for ComicInfo.xml metadata.
    #[arg(long)]
    summary: Option<String>,
    /// The number of digits in the volume number to use. If set to 0, the width fits the largest volume number.
    #[arg(long, default_value_t = 3)]
    volume_digits: usize,
    /// Directories and archives to convert.
    path: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
enum Manga {
    Yes,
    No,
    YesAndRightToLeft,
}

impl FromStr for Manga {
    type Err = Error;

    #[inline]
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "Yes" => Ok(Manga::Yes),
            "No" => Ok(Manga::No),
            "YesAndRightToLeft" => Ok(Manga::YesAndRightToLeft),
            _ => Err(Error::from(Message::InvalidManga(s.to_owned()))),
        }
    }
}

impl fmt::Display for Manga {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Manga::Yes => write!(f, "Yes"),
            Manga::No => write!(f, "No"),
            Manga::YesAndRightToLeft => write!(f, "YesAndRightToLeft"),
        }
    }
}

enum To {
    First,
    Last,
    MostPages,
    Largest,
    Smallest,
    Index(usize),
    Regex(Regex),
}

impl To {
    /// Picks a book from the list according to the strategy.
    fn pick(&self, books: &[Rc<Book>]) -> Option<usize> {
        match *self {
            To::First if !books.is_empty() => Some(0),
            To::Last => books.len().checked_sub(1),
            To::MostPages => books
                .iter()
                .enumerate()
                .max_by_key(|(_, b)| b.pages.len())
                .map(|(i, _)| i),
            To::Largest => books
                .iter()
                .enumerate()
                .max_by_key(|(_, b)| b.bytes())
                .map(|(i, _)| i),
            To::Smallest => books
                .iter()
                .enumerate()
                .min_by_key(|(_, b)| b.bytes())
                .map(|(i, _)| i),
            To::Index(n) if n < books.len() => Some(n),
            To::Regex(ref re) => books
                .iter()
                .enumerate()
                .find(|(_, book)| re.is_match(&book.label))
                .map(|(i, _)| i),
            _ => None,
        }
    }
}

impl FromStr for To {
    type Err = Error;

    #[inline]
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "first" => Ok(To::First),
            "last" => Ok(To::Last),
            "most-pages" => Ok(To::MostPages),
            "largest" => Ok(To::Largest),
            "smallest" => Ok(To::Smallest),
            "" => Err(Error::from(Message::MissingPickTarget)),
            s => {
                if let Ok(n) = s.parse::<usize>() {
                    return Ok(To::Index(n));
                }

                let re = match s.strip_prefix('/').and_then(|s| s.strip_suffix('/')) {
                    Some(re) => re,
                    None => s,
                };

                let re = Regex::new(re).with_context(|| Message::ParsingRegex(re.to_owned()))?;
                Ok(To::Regex(re))
            }
        }
    }
}

impl fmt::Display for To {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            To::First => write!(f, "first"),
            To::Last => write!(f, "last"),
            To::MostPages => write!(f, "most-pages"),
            To::Largest => write!(f, "largest"),
            To::Smallest => write!(f, "smallest"),
            To::Index(n) => n.fmt(f),
            To::Regex(re) => re.fmt(f),
        }
    }
}

#[derive(Clone)]
enum Pat {
    Full,
    Regex(Regex),
    Single(u32),
    RangeInclusive(u32, u32),
    Range(u32, u32),
    RangeOpen(u32),
    RangeTo(u32),
    RangeToInclusive(u32),
}

impl Pat {
    /// Parses a book number or a range of book numbers, returning `None` if
    /// the input is neither. Something with `..` in it is only a range if it
    /// has a number on either side, or is `..` alone.
    fn parse_range(s: &str) -> Result<Option<Pat>> {
        let s = s.trim();

        if let Some((from, to)) = s.split_once("..=") {
            let from = from.trim();
            let to = to.trim();

            if !is_number(from) && !is_number(to) {
                return Ok(None);
            }

            if from.is_empty() {
                let to = parse_number(to)?;
                return Ok(Some(Pat::RangeToInclusive(to)));
            }

            let from = parse_number(from)?;
            let to = parse_number(to)?;
            return Ok(Some(Pat::RangeInclusive(from, to)));
        };

        if let Some((from, to)) = s.split_once("..") {
            let from = from.trim();
            let to = to.trim();

            if from.is_empty() && to.is_empty() {
                return Ok(Some(Pat::Full));
            }

            if !is_number(from) && !is_number(to) {
                return Ok(None);
            }

            if from.is_empty() {
                let to = parse_number(to)?;
                return Ok(Some(Pat::RangeTo(to)));
            }

            let from = parse_number(from)?;

            if to.is_empty() {
                return Ok(Some(Pat::RangeOpen(from)));
            }

            let to = parse_number(to)?;
            return Ok(Some(Pat::Range(from, to)));
        };

        if let Ok(n) = s.parse::<u32>() {
            return Ok(Some(Pat::Single(n)));
        }
        Ok(None)
    }

    /// Returns true if the book number matches the predicate.
    fn matches(&self, label: &str, number: u32) -> bool {
        match *self {
            Pat::Full => true,
            Pat::Regex(ref re) => re.is_match(label),
            Pat::Single(n) => n == number,
            Pat::RangeInclusive(start, end) => (start..=end).contains(&number),
            Pat::Range(start, end) => (start..end).contains(&number),
            Pat::RangeOpen(start) => (start..).contains(&number),
            Pat::RangeTo(end) => (..end).contains(&number),
            Pat::RangeToInclusive(end) => (..=end).contains(&number),
        }
    }
}

impl FromStr for Pat {
    type Err = Error;

    #[inline]
    fn from_str(s: &str) -> Result<Self> {
        let s = s.trim();

        if let Some(s) = s.strip_prefix('/')
            && let Some(s) = s.strip_suffix('/')
        {
            let regex = Regex::new(s).with_context(|| Message::ParsingRegex(s.to_owned()))?;
            return Ok(Pat::Regex(regex));
        }

        if let Some(pat) = Pat::parse_range(s)? {
            return Ok(pat);
        }

        if s == "full" {
            return Ok(Pat::Full);
        }

        let regex = Regex::new(s).with_context(|| Message::ParsingRegex(s.to_owned()))?;
        Ok(Pat::Regex(regex))
    }
}

struct Match {
    /// Which volumes, or with a regex which books, the target applies to.
    from: Pat,
    /// The target to pick if the predicate matches.
    to: To,
}

impl Match {
    fn pick(&self, volume: &Volume) -> Option<usize> {
        if let Pat::Regex(re) = &self.from {
            let (indexes, books): (Vec<_>, Vec<_>) = volume
                .books
                .iter()
                .enumerate()
                .filter(|(_, book)| re.is_match(&book.label))
                .map(|(i, book)| (i, book.clone()))
                .unzip();

            return indexes.get(self.to.pick(&books)?).copied();
        }

        if self.from.matches("", volume.number) {
            return self.to.pick(&volume.books);
        }

        None
    }
}

#[derive(Default)]
struct Picker {
    matches: Vec<Match>,
    catch_all: Vec<To>,
}

impl Picker {
    /// Parse a comma-separated list of predicates to add to the picker.
    fn parse(&mut self, input: &str) -> Result<()> {
        let predicates = split_predicates(input)?;

        for p in &predicates {
            let result = self.parse_one(p.trim());

            if predicates.len() > 1 {
                result.with_context(|| Message::ParsingPredicate((*p).to_owned()))?;
            } else {
                result?;
            }
        }

        Ok(())
    }

    /// Parse a single `[from=]to` predicate, where `from` is a book number, a
    /// range or a `/regex/`.
    fn parse_one(&mut self, p: &str) -> Result<()> {
        if p.is_empty() {
            return Err(Error::from(Message::EmptyPickPredicate));
        }

        if p.starts_with('/') {
            let end = regex_end(p).context(Message::MissingRegexEnd)?;
            let re = &p[1..end];
            let rest = p[end + 1..].trim();

            if rest.is_empty() {
                let re = Regex::new(re).with_context(|| Message::ParsingRegex(re.to_owned()))?;
                self.catch_all.push(To::Regex(re));
                return Ok(());
            }

            let Some(to) = rest.strip_prefix('=') else {
                return Err(Error::from(Message::ExpectedEquals(rest.to_owned())));
            };

            let re = Regex::new(re).with_context(|| Message::ParsingRegex(re.to_owned()))?;
            let to = to.trim().parse()?;
            self.matches.push(Match {
                from: Pat::Regex(re),
                to,
            });
            return Ok(());
        }

        // The separator is the first '=' that follows a book number or range,
        // skipping the '=' of an inclusive range like '..=5'.
        for (i, _) in p.match_indices('=') {
            let from = &p[..i];

            if from.ends_with("..")
                && p[i + 1..]
                    .trim_start()
                    .starts_with(|c: char| c.is_ascii_digit())
            {
                continue;
            }

            if let Ok(Some(from)) = Pat::parse_range(from) {
                let to = p[i + 1..].trim().parse()?;
                self.matches.push(Match { from, to });
                return Ok(());
            }
        }

        if let Ok(Some(pat)) = Pat::parse_range(p)
            && !matches!(pat, Pat::Single(..))
        {
            return Err(Error::from(Message::RangeWithoutTarget(p.to_owned())));
        }

        self.catch_all.push(p.parse()?);
        Ok(())
    }

    /// Returns the index of the book to pick, or None if no predicate matched.
    fn pick(&self, volume: &Volume) -> Option<usize> {
        for m in &self.matches {
            if let Some(index) = m.pick(volume) {
                return Some(index);
            }
        }

        for what in &self.catch_all {
            if let Some(index) = what.pick(&volume.books) {
                return Some(index);
            }
        }

        None
    }
}

/// Tests if `s` is written as a number, even one which is out of range.
fn is_number(s: &str) -> bool {
    let digits = s.strip_prefix('+').unwrap_or(s);
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

fn parse_number(s: &str) -> Result<u32> {
    s.parse()
        .with_context(|| Message::ParsingNumber(s.to_owned()))
}

/// Returns the index of the '/' closing a regex that starts at the beginning
/// of `s`, skipping escaped characters.
fn regex_end(s: &str) -> Option<usize> {
    let mut it = s.char_indices().skip(1);

    while let Some((i, c)) = it.next() {
        match c {
            '\\' => {
                it.next();
            }
            '/' => return Some(i),
            _ => {}
        }
    }

    None
}

/// Splits pick predicates on commas, except for commas inside of a `/regex/`
/// which starts a predicate or follows its '='.
fn split_predicates(input: &str) -> Result<Vec<&str>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut regex_may_open = true;
    let mut i = 0;

    while let Some(c) = input[i..].chars().next() {
        match c {
            '/' if regex_may_open => {
                let end = regex_end(&input[i..]).context(Message::MissingRegexEnd)?;
                i += end + 1;
                regex_may_open = false;
                continue;
            }
            ',' => {
                out.push(&input[start..i]);
                start = i + 1;
                regex_may_open = true;
            }
            '=' => {
                regex_may_open = true;
            }
            c if c.is_whitespace() => {}
            _ => {
                regex_may_open = false;
            }
        }

        i += c.len_utf8();
    }

    out.push(&input[start..]);
    Ok(out)
}

/// Coerce accepted file extensions into their canonical form.
fn as_ext(ext: &str) -> Option<&'static str> {
    if ext.eq_ignore_ascii_case("jpeg") || ext.eq_ignore_ascii_case("jpg") {
        return Some("jpg");
    }

    if ext.eq_ignore_ascii_case("tiff") || ext.eq_ignore_ascii_case("tif") {
        return Some("tif");
    }

    if ext.eq_ignore_ascii_case("png") {
        return Some("png");
    }

    if ext.eq_ignore_ascii_case("gif") {
        return Some("gif");
    }

    if ext.eq_ignore_ascii_case("bmp") {
        return Some("bmp");
    }

    if ext.eq_ignore_ascii_case("webp") {
        return Some("webp");
    }

    if ext.eq_ignore_ascii_case("avif") {
        return Some("avif");
    }

    None
}

impl fmt::Display for BookLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BookLocation::Directory { dir } => dir.display().fmt(f),
            BookLocation::Archive { path, dir, .. } if dir.as_str().is_empty() => {
                path.display().fmt(f)
            }
            BookLocation::Archive { path, dir, .. } => write!(f, "{}/{dir}", path.display()),
        }
    }
}

/// Runs bookvert, reporting what it does to `scope`.
pub fn entry(scope: &Scope, opts: &Bookvert) -> Result<()> {
    let mut picker = Picker::default();

    for pat in &opts.pick {
        picker
            .parse(pat)
            .with_context(|| Message::ParsingPickPredicate(pat.clone()))?;
    }

    let books = scope
        .step("scanning")
        .run(|scope| scan(scope, &opts.path))?;

    let step = scope.step("grouping");
    let mut state = group_books(&step, opts, &picker, books);
    step.ok();

    if state.volumes.is_empty() {
        scope.warning("No books found or matched");
        return Ok(());
    }

    // Automatically determine name to use if possible.
    'name: {
        if let Some(name) = &opts.name {
            state.name = Some(name.clone());
            break 'name;
        }

        let mut it = state.names.iter();

        if let Some(first) = it.next()
            && it.next().is_none()
        {
            state.name = Some(first.to_string());
            break 'name;
        }
    }

    scope
        .step("picking")
        .run(|scope| pick(scope, opts, &mut state))?;

    let volume_name = state.name.as_deref().context(Message::MissingVolumeName)?;
    write_volumes(scope, opts, &state, volume_name)
}

/// Finds the books in `paths`, from directories of images and from archives.
fn scan(scope: &Scope, paths: &[PathBuf]) -> Result<BTreeMap<BookLocation, Book>> {
    let mut files = Vec::new();
    let mut archives = Vec::new();

    for from_path in paths {
        scope.activity(from_path.display());

        let walk = WalkBuilder::new(from_path)
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .parents(false)
            .build();

        for p in walk {
            let entry = p.with_context(|| Message::Walking(from_path.clone()))?;

            let Some(ty) = entry.file_type() else {
                continue;
            };

            if !ty.is_file() {
                continue;
            }

            let path = entry.into_path();

            if let Some(archive) = path
                .extension()
                .and_then(|e| Archive::from_ext(e.to_str()?))
            {
                archives.push((path, archive));
                continue;
            }

            let Some(ext) = path.extension().and_then(OsStr::to_str).and_then(as_ext) else {
                continue;
            };

            files.push((from_path, path, ext));
        }
    }

    scope.clear_activity();
    files.sort_by(|(a_from, a, _), (b_from, b, _)| {
        a_from.cmp(b_from).then_with(|| {
            natural_cmp(
                a.as_os_str().as_encoded_bytes(),
                b.as_os_str().as_encoded_bytes(),
            )
        })
    });

    let mut books = directory_books(&files, |path| {
        Ok((fs::canonicalize(path)?, fs::metadata(path)?.len()))
    })?;

    let archives = unique_archives(archives, |path| {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
    });

    let total = archives.len();

    for (n, (archive_path, archive)) in archives.into_iter().enumerate() {
        scope.progress(n, total);

        // A broken archive fails its own step, and the others are still read.
        _ = scope
            .step(format_args!("reading {}", archive_path.display()))
            .run(|scope| read_archive(scope, &archive_path, archive, &mut books));
    }

    scope.clear_progress();
    scope.result(format_args!(
        "{} {}",
        books.len(),
        plural(books.len(), "book")
    ));
    Ok(books)
}

/// Builds the books of the directories of `files`, each given with the input it
/// was found through. `stat` says where a file is and how large it is, so that
/// one which overlapping inputs find again is only a page once.
fn directory_books(
    files: &[(&PathBuf, PathBuf, &'static str)],
    mut stat: impl FnMut(&Path) -> io::Result<(PathBuf, u64)>,
) -> Result<BTreeMap<BookLocation, Book>> {
    let mut books = BTreeMap::<BookLocation, _>::new();
    let mut seen = HashSet::new();

    for &(from_path, ref from, ext) in files {
        let Some(dir) = from.parent() else {
            continue;
        };

        let Some(path) = from
            .file_name()
            .and_then(OsStr::to_str)
            .map(RelativePath::new)
        else {
            continue;
        };

        let (place, size) = stat(from).with_context(|| Message::ReadingMetadata(from.clone()))?;

        if seen.contains(&place) {
            continue;
        }

        let location = BookLocation::Directory {
            dir: dir.to_owned(),
        };

        let book = match books.entry(location) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let Some(book) = directory_book(from_path, dir) else {
                    continue;
                };

                e.insert(book)
            }
        };

        seen.insert(place);

        book.pages.push(Page {
            path: path.to_owned(),
            metadata: PageMetadata { size },
            ext,
        });
    }

    Ok(books)
}

/// Keeps the first of the `archives` which `place` says are the same file.
fn unique_archives(
    mut archives: Vec<(PathBuf, Archive)>,
    place: impl Fn(&Path) -> PathBuf,
) -> Vec<(PathBuf, Archive)> {
    let mut seen = HashSet::new();
    archives.retain(|(path, _)| seen.insert(place(path)));
    archives
}

/// Compares names so that `page2` sorts before `page10`: runs of digits by
/// their value and everything else byte by byte. Names which only differ in
/// leading zeros are ordered by their bytes, so only equal names are equal.
fn natural_cmp(a: &[u8], b: &[u8]) -> Ordering {
    let (mut x, mut y) = (a, b);

    loop {
        let (Some((&c, x_rest)), Some((&d, y_rest))) = (x.split_first(), y.split_first()) else {
            return x.len().cmp(&y.len()).then_with(|| a.cmp(b));
        };

        let ord = if c.is_ascii_digit() && d.is_ascii_digit() {
            let (m, x_rest) = split_number(x);
            let (n, y_rest) = split_number(y);
            (x, y) = (x_rest, y_rest);
            // Without leading zeros, a longer number is a larger one.
            m.len().cmp(&n.len()).then_with(|| m.cmp(n))
        } else {
            (x, y) = (x_rest, y_rest);
            c.cmp(&d)
        };

        if ord.is_ne() {
            return ord;
        }
    }
}

/// Splits off the digits `input` starts with, dropping their leading zeros.
fn split_number(mut input: &[u8]) -> (&[u8], &[u8]) {
    while let Some(rest) = input.strip_prefix(b"0") {
        input = rest;
    }

    let end = input.iter().take_while(|c| c.is_ascii_digit()).count();
    input.split_at_checked(end).unwrap_or((input, &[]))
}

/// Builds the book of the pages in `dir`, found through the input `from_path`.
fn directory_book(from_path: &Path, dir: &Path) -> Option<Book> {
    let dir_name = dir.file_name()?.to_str()?;
    let name = RelativePathBuf::from_path(dir.strip_prefix(from_path).ok()?).ok()?;
    let (number, numbers) = volume_number(dir_name);

    let label = if name.as_str().is_empty() {
        dir_name
    } else {
        name.as_str()
    };

    Some(Book {
        source: BookSource {
            path: dir.to_owned(),
            kind: BookSourceType::Directory,
        },
        label: label.to_owned(),
        name: name.to_string(),
        pages: Vec::new(),
        number,
        numbers,
    })
}

/// Adds the books inside of an archive to `books`.
fn read_archive(
    scope: &Scope,
    archive_path: &Path,
    archive: Archive,
    books: &mut BTreeMap<BookLocation, Book>,
) -> Result<(), archive::Error> {
    let mut pages = Vec::new();
    let mut skipped = Vec::new();

    let result = archive.enumerate(
        archive_path,
        &mut |path, m| {
            if let Some(ext) = path.extension().and_then(as_ext) {
                pages.push(Page {
                    path: path.to_owned(),
                    metadata: PageMetadata { size: m.size },
                    ext,
                });
            }

            Ok(())
        },
        &mut |name| skipped.push(name.to_owned()),
    );

    for name in skipped {
        let message = format!("Skipped unsafe entry name {}", escape(&name));
        scope.emit(Diagnostic::warning(message).file(archive_path.display()));
    }

    result?;

    let found = archive_books(archive_path, archive, pages);
    let count = found.len();
    books.extend(found);

    scope.result(format_args!("{count} {}", plural(count, "book")));
    Ok(())
}

/// Builds the books of the `pages` in an archive, one for each directory.
fn archive_books(
    archive_path: &Path,
    archive: Archive,
    mut pages: Vec<Page>,
) -> BTreeMap<BookLocation, Book> {
    pages.sort_by(|a, b| natural_cmp(a.path.as_str().as_bytes(), b.path.as_str().as_bytes()));

    let mut pages_by_dir = BTreeMap::<_, Vec<_>>::new();

    for page in pages {
        let Some(dir) = page.path.parent() else {
            continue;
        };

        pages_by_dir.entry(dir.to_owned()).or_default().push(page);
    }

    let archive_name = archive_path.file_stem().unwrap_or(archive_path.as_os_str());
    let archive_label = archive_name.to_string_lossy();
    let single = pages_by_dir.len() <= 1;
    let mut books = BTreeMap::new();

    for (dir, pages) in pages_by_dir {
        let is_root = dir.as_str().is_empty();

        // The only book, or the pages at the archive root, are numbered by
        // the archive name; other directories by their own name.
        let numbered_by = if single || is_root {
            archive_name.to_str()
        } else {
            dir.file_name()
        };

        let (number, numbers) = numbered_by.map(volume_number).unwrap_or_default();

        let label = if is_root {
            archive_label.to_string()
        } else {
            format!("{archive_label}/{dir}")
        };

        let book = Book {
            source: BookSource {
                path: archive_path.to_owned(),
                kind: BookSourceType::Archive(archive),
            },
            label,
            name: dir.to_string(),
            pages,
            number,
            numbers,
        };

        let location = BookLocation::Archive {
            path: archive_path.to_owned(),
            archive,
            dir,
        };

        books.insert(location, book);
    }

    books
}

/// Groups books into volumes by their number, keeping those `opts` includes,
/// and picks a book for each volume where `picker` says which.
fn group_books(
    scope: &Scope,
    opts: &Bookvert,
    picker: &Picker,
    books: BTreeMap<BookLocation, Book>,
) -> State {
    let mut by_number = BTreeMap::<_, Vec<_>>::new();
    let mut state = State::default();

    for (location, book) in books {
        if book.number.is_none() {
            let diagnostic = Diagnostic::warning("Skipped, no volume number in the name");
            scope.emit(diagnostic.file(&location));
        }

        if let (Some(number), [_, _, ..]) = (book.number, &book.numbers[..]) {
            let numbers = book
                .numbers
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ");

            let message = format!("Several numbers in the name ({numbers}), using volume {number}");
            scope.emit(Diagnostic::warning(message).file(&location));
        }

        let book = Rc::new(book);

        // An empty name (e.g. images at the input or archive root) is never a series name.
        if !book.name.trim().is_empty() {
            state.names.insert(book.name.clone());
        }

        if let Some(number) = book.number {
            by_number.entry(number).or_default().push(book);
        }
    }

    for value in by_number.values_mut() {
        value.sort_by(|a, b| a.key().cmp(&b.key()));
    }

    if !opts.include.is_empty() {
        for (&number, books) in by_number.iter_mut() {
            books.retain(|book| {
                opts.include
                    .iter()
                    .any(|pat| pat.matches(&book.label, number))
            });
        }
    }

    if !opts.exclude.is_empty() {
        for (&number, books) in by_number.iter_mut() {
            books.retain(|book| {
                !opts
                    .exclude
                    .iter()
                    .any(|pat| pat.matches(&book.label, number))
            });
        }
    }

    by_number.retain(|_, books| !books.is_empty());

    for (number, books) in by_number {
        let mut volume = Volume {
            number,
            books,
            picked: None,
        };

        if volume.books.len() == 1 {
            volume.picked = Some(0);
        } else {
            volume.picked = picker.pick(&volume);
        }

        state.volumes.push(volume);
    }

    let count = state.volumes.len();
    scope.result(format_args!("{count} {}", plural(count, "volume")));
    state
}

/// Settles the series name and a book for each volume, in the interactive
/// picker unless `--non-interactive` is set.
fn pick(scope: &Scope, opts: &Bookvert, state: &mut State) -> Result<()> {
    if opts.non_interactive {
        if !check_picks(scope, state) {
            return Err(Error::from(Message::NonInteractiveErrors));
        }
    } else {
        // The picker draws on the terminal and reads keys from it.
        let _terminal = scope.interactive();
        let mut app = App::default();

        if !app.run(state)? {
            return Err(Error::from(Message::UserCancelled));
        }
    }

    let picked = state.picked();
    scope.result(format_args!("{picked} {}", plural(picked, "volume")));
    Ok(())
}

/// Emits an error for the series name and for each volume which still needs
/// a choice, returning `true` if there are none.
fn check_picks(scope: &Scope, state: &State) -> bool {
    let mut is_fine = true;

    if state.name.is_none() {
        let mut diagnostic =
            Diagnostic::error("The series has no name").hint("use `--name <name>` to set one");

        for name in &state.names {
            diagnostic = diagnostic.note(format_args!("found {}", escape(name)));
        }

        scope.emit(diagnostic);
        is_fine = false;
    }

    for volume in &state.volumes {
        if volume.picked.is_some() {
            continue;
        }

        let number = volume.number;

        let mut diagnostic =
            Diagnostic::error(format_args!("Volume {number:03} has more than one match")).hint(
                format_args!("use something like `-p {number}=0` to pick one"),
            );

        for (idx, book) in volume.books.iter().enumerate() {
            diagnostic = diagnostic.note(format_args!(
                "{idx}: {} ({} {}, {}) from {}",
                escape(&book.label),
                book.pages.len(),
                plural(book.pages.len(), "page"),
                fanfare::bytes(book.bytes()),
                book.source.path.display(),
            ));
        }

        scope.emit(diagnostic);
        is_fine = false;
    }

    is_fine
}

/// Writes the picked book of each volume, as a task of its own.
fn write_volumes(scope: &Scope, opts: &Bookvert, state: &State, volume_name: &str) -> Result<()> {
    let volume_digits = if opts.volume_digits == 0 {
        let max = state.volumes.iter().map(|v| v.number).max().unwrap_or(0);
        max.checked_ilog10().map_or(1, |n| n as usize + 1)
    } else {
        opts.volume_digits
    };

    let name = if opts.dry_run {
        "writing (dry run)"
    } else {
        "writing"
    };

    let group = scope.group(name, state.picked());
    let mut failed = 0usize;

    for volume in &state.volumes {
        let Some(book) = volume.selected() else {
            continue;
        };

        if scope.interrupt().is_set() {
            return Err(Error::from(Message::Interrupted));
        }

        let file_name = format!(
            "{volume_name} {:0width$}",
            volume.number,
            width = volume_digits
        );

        let task = group.task(format_args!("{file_name}.cbz"));

        if task
            .run(|scope| write_volume(scope, opts, volume_name, volume, book, &file_name))
            .is_err()
        {
            failed += 1;
        }
    }

    match failed {
        0 => Ok(()),
        1 => Err(Error::from(Message::OneVolumeFailed)),
        n => Err(Error::from(Message::VolumesFailed(n))),
    }
}

/// Writes `book` as the .cbz archive `file_name` in the output directory.
fn write_volume(
    scope: &Scope,
    opts: &Bookvert,
    volume_name: &str,
    volume: &Volume,
    book: &Book,
    file_name: &str,
) -> Result<()> {
    // The name may contain separators, which places the file in a
    // subdirectory, but it must never leave --out.
    if !Path::new(file_name)
        .components()
        .all(|part| matches!(part, Component::Normal(..)))
    {
        return Err(Error::from(Message::OutsideOutput {
            name: escape(file_name).into_owned(),
            out: opts.out.clone(),
        }));
    }

    let mut target = opts.out.join(file_name);
    target.add_extension("cbz");

    let source = book.source.path.display();
    scope.activity(&source);

    let comic_info = config_info(opts, volume_name, volume, book).context(Message::ComicInfo)?;
    scope.output(&comic_info);

    if target.exists() && !opts.force {
        scope.skip_task("already exists, pass `--force` to overwrite it");
        return Ok(());
    }

    let missing;
    let size;
    let mut part = None;

    if opts.dry_run {
        let (sink, m) = write_book(CountingSink::default(), &comic_info, book)?;
        missing = m;
        size = sink.len;
    } else {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .with_context(|| Message::CreatingParentDir(parent.to_owned()))?;
        }

        let p = PartFile::create(&target)?;
        let (w, m) = write_book(BufWriter::new(&p.file), &comic_info, book)
            .with_context(|| Message::WritingFile(p.path.clone()))?;
        w.into_inner()
            .map_err(|e| e.into_error())
            .with_context(|| Message::WritingFile(p.path.clone()))?;
        missing = m;
        size = p
            .file
            .metadata()
            .with_context(|| Message::ReadingMetadata(p.path.clone()))?
            .len();
        part = Some(p);
    }

    if !missing.is_empty() {
        let mut pages = String::new();

        for page in &missing {
            pages.push_str(page.path.as_str());
            pages.push('\n');
        }

        scope.output(pages);
        return Err(Error::from(Message::MissingPages(missing.len())));
    }

    if let Some(part) = part {
        part.commit(&target)?;
    }

    scope.result(format_args!(
        "{} {}, {} from {source}",
        book.pages.len(),
        plural(book.pages.len(), "page"),
        fanfare::bytes(size)
    ));

    let mut list = List::default();
    list.push(Text::new().path(target.display().to_string()));
    scope.print(list);
    Ok(())
}

fn plural(count: usize, word: &str) -> Cow<'_, str> {
    if count == 1 {
        Cow::Borrowed(word)
    } else {
        Cow::Owned(format!("{word}s"))
    }
}

/// Write a book as a .cbz archive into `out`, returning the writer and any
/// pages which were not found in the source.
fn write_book<'a, W>(out: W, comic_info: &str, book: &'a Book) -> Result<(W, Vec<&'a Page>)>
where
    W: Write + Seek,
{
    let mut w = ZipWriter::new(out);

    match write_entries(&mut w, comic_info, book) {
        Ok(missing) => Ok((w.finish().context(Message::FinishingArchive)?, missing)),
        Err(e) => {
            // Dropping the writer would finalize the archive and print any
            // failure to stderr, but the partial output is discarded anyway.
            mem::forget(w);
            Err(e)
        }
    }
}

fn write_entries<'a, W>(
    w: &mut ZipWriter<W>,
    comic_info: &str,
    book: &'a Book,
) -> Result<Vec<&'a Page>>
where
    W: Write + Seek,
{
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .unix_permissions(0o644);

    w.start_file("ComicInfo.xml", options)
        .context(Message::WritingEntry("ComicInfo.xml"))?;
    w.write_all(comic_info.as_bytes())
        .context(Message::WritingEntry("ComicInfo.xml"))?;

    let mut pages_by_path = book
        .pages
        .iter()
        .enumerate()
        .map(|(index, p)| (p.path.as_relative_path(), (index, p)))
        .collect::<BTreeMap<_, _>>();

    // Get the number of page digits needed to fit all pages.
    let page_digits = book.pages.len().max(1).ilog10() as usize + 1;

    let mut err = None::<ZipError>;
    let mut contents = Vec::new();

    book.read(&mut |e| {
        if err.is_some() {
            return Ok(());
        }

        let Some(path) = e.path() else {
            return Ok(());
        };

        let Some((index, page)) = pages_by_path.remove(path) else {
            return Ok(());
        };

        contents.clear();
        e.read_to_end(&mut contents)?;

        let name = format!("p{index:0width$}.{}", page.ext, width = page_digits);

        if let Err(e) = w.start_file(&name, options) {
            err = Some(e);
            return Ok(());
        }

        if let Err(e) = w.write_all(&contents) {
            err = Some(e.into());
            return Ok(());
        }

        Ok(())
    })?;

    if let Some(e) = err {
        return Err(e).context(Message::ReadingBookPages);
    }

    Ok(pages_by_path.into_values().map(|(_, page)| page).collect())
}

/// A seekable sink which discards its data and only tracks its length.
#[derive(Default)]
struct CountingSink {
    pos: u64,
    len: u64,
}

impl Write for CountingSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pos += buf.len() as u64;
        self.len = self.len.max(self.pos);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for CountingSink {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let pos = match pos {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
            SeekFrom::Current(n) => self.pos.checked_add_signed(n),
        };

        self.pos = pos.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.pos)
    }
}

/// A temporary file next to a target, which is removed unless committed.
struct PartFile {
    path: PathBuf,
    file: File,
    committed: bool,
}

impl PartFile {
    fn create(target: &Path) -> Result<Self> {
        let mut path = target.to_owned();
        path.add_extension("part");

        let file = File::create(&path).with_context(|| Message::CreatingFile(path.clone()))?;

        Ok(Self {
            path,
            file,
            committed: false,
        })
    }

    /// Sync the file and atomically rename it over `target`.
    fn commit(mut self, target: &Path) -> Result<()> {
        self.file
            .sync_all()
            .with_context(|| Message::WritingFile(self.path.clone()))?;

        fs::rename(&self.path, target).with_context(|| Message::Renaming {
            from: self.path.clone(),
            to: target.to_owned(),
        })?;

        self.committed = true;
        Ok(())
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        if !self.committed {
            _ = fs::remove_file(&self.path);
        }
    }
}

/// Words which introduce a volume number, compared case-insensitively. They
/// match as a whole word ("Vol 5", "Vol. 5") or as a prefix of the number
/// ("Vol5", "v2"). `#` is handled separately since it is not alphanumeric.
const VOLUME_KEYWORDS: &[&str] = &["vol", "volume", "v", "ch", "chapter"];

/// Determines the volume number of a book from its name.
///
/// This is the number following the first volume keyword, else the last number
/// in the name. Returns the chosen number and every number in the name.
fn volume_number(input: &str) -> (Option<u32>, Vec<u32>) {
    let mut numbers = Vec::new();
    let mut keyword = None;
    // Whether the previous token was a bare keyword or `#`.
    let mut after_keyword = false;
    let mut rest = input;

    while let Some(n) = rest.find(|c: char| c.is_alphanumeric() || c == '#') {
        rest = &rest[n..];

        if let Some(r) = rest.strip_prefix('#') {
            rest = r;
            after_keyword = true;
            continue;
        }

        let end = rest
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(rest.len());

        let token;
        (token, rest) = rest.split_at(end);

        let prefix = token.trim_end_matches(|c: char| c.is_numeric());
        let is_keyword = |word: &str| VOLUME_KEYWORDS.iter().any(|k| word.eq_ignore_ascii_case(k));

        let Ok(number) = token.trim_matches(|c: char| !c.is_numeric()).parse() else {
            after_keyword = is_keyword(token);
            continue;
        };

        numbers.push(number);

        if keyword.is_none() && (after_keyword || (prefix != token && is_keyword(prefix))) {
            keyword = Some(number);
        }

        after_keyword = false;
    }

    (keyword.or(numbers.last().copied()), numbers)
}

/// Generates the ComicInfo.xml content of a volume.
fn config_info(
    opts: &Bookvert,
    name: &str,
    volume: &Volume,
    book: &Book,
) -> Result<String, fmt::Error> {
    let mut o = String::new();

    writeln!(o, "<?xml version=\"1.0\" encoding=\"utf-8\"?>")?;
    writeln!(
        o,
        "<ComicInfo xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\">"
    )?;

    writeln!(
        o,
        "  <Title>{}</Title>",
        xml_escape(&title(name, volume.number))
    )?;

    let series = opts.series.as_deref().unwrap_or(name);
    writeln!(o, "  <Series>{}</Series>", xml_escape(series))?;
    writeln!(o, "  <Number>{}</Number>", volume.number)?;
    writeln!(o, "  <PageCount>{}</PageCount>", book.pages.len())?;

    if let Some(author) = &opts.author {
        writeln!(o, "  <Writer>{}</Writer>", xml_escape(author))?;
    }

    if let Some(artist) = &opts.artist {
        writeln!(o, "  <Penciller>{}</Penciller>", xml_escape(artist))?;
    }

    if let Some(publisher) = &opts.publisher {
        writeln!(o, "  <Publisher>{}</Publisher>", xml_escape(publisher))?;
    }

    if let Some(genre) = &opts.genre {
        writeln!(o, "  <Genre>{}</Genre>", xml_escape(genre))?;
    }

    if let Some(language) = &opts.language {
        writeln!(o, "  <LanguageISO>{language}</LanguageISO>")?;
    }

    if let Some(manga) = &opts.manga {
        writeln!(o, "  <Manga>{manga}</Manga>")?;
    }

    if let Some(summary) = &opts.summary {
        writeln!(o, "  <Summary>{}</Summary>", xml_escape(summary))?;
    }

    writeln!(o, "</ComicInfo>")?;
    Ok(o)
}

/// The title of a volume, which is its series name and number.
fn title(name: &str, number: u32) -> String {
    if name.is_empty() {
        number.to_string()
    } else {
        format!("{name} {number}")
    }
}

/// Terminal escape.
fn escape(input: &str) -> Cow<'_, str> {
    let mut escaped = String::new();

    let n = 'escape: {
        // If we encounter a character that has to be escaped, copy it to the
        // escaped string and switch to escaped processing.
        for (n, c) in input.char_indices() {
            if !matches!(c, '"' | '\\') && !c.is_whitespace() {
                continue;
            }

            escaped.push('"');
            escaped.push_str(&input[..n]);
            break 'escape n;
        }

        return Cow::Borrowed(input);
    };

    for c in input[n..].chars() {
        let mut dst = [0u8; 4];

        escaped.push_str(match c {
            '"' => "\\\"",
            '\\' => "\\\\",
            c => c.encode_utf8(&mut dst),
        });
    }

    escaped.push('"');
    Cow::Owned(escaped)
}

/// Escapes special XML characters.
fn xml_escape(input: &str) -> Cow<'_, str> {
    let mut escaped = String::new();

    let n = 'escape: {
        for (n, c) in input.char_indices() {
            if !matches!(c, '&' | '<' | '>' | '"' | '\'') {
                continue;
            }

            break 'escape n;
        }

        return Cow::Borrowed(input);
    };

    escaped.push_str(&input[..n]);

    for c in input[n..].chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            c => escaped.push(c),
        }
    }

    Cow::Owned(escaped)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Component, Path, PathBuf};
    use std::rc::Rc;

    use archive::Archive;
    use clap::Parser;
    use fanfare::Severity;
    use fanfare::testing::{Outcome, Recorder};
    use relative_path::RelativePathBuf;

    use super::{
        Book, BookLocation, BookSource, BookSourceType, Bookvert, Page, PageMetadata, Pat, Picker,
        State, Volume, archive_books, check_picks, config_info, directory_book, directory_books,
        group_books, natural_cmp, unique_archives, write_volumes,
    };

    fn book(dir: &str, name: &str, pages: usize) -> Book {
        let (number, numbers) = super::volume_number(name);

        Book {
            source: BookSource {
                path: PathBuf::from(dir).join(name),
                kind: BookSourceType::Directory,
            },
            label: name.to_owned(),
            name: name.to_owned(),
            pages: (0..pages)
                .map(|n| Page {
                    path: RelativePathBuf::from(format!("{n}.jpg")),
                    metadata: PageMetadata { size: 100 },
                    ext: "jpg",
                })
                .collect(),
            number,
            numbers,
        }
    }

    fn opts(args: &[&str]) -> Bookvert {
        Bookvert::try_parse_from(["bookvert"].iter().chain(args)).unwrap()
    }

    #[test]
    fn grouping_warns_about_names() {
        let mut books = BTreeMap::new();

        for name in ["Chapter 1", "Chapter 1 fix", "Season 2 Vol 3", "Extras"] {
            let location = BookLocation::Directory {
                dir: PathBuf::from("in").join(name),
            };

            books.insert(location, book("in", name, 2));
        }

        let opts = opts(&[]);
        let recorder = Recorder::new();
        let state = group_books(&recorder, &opts, &Picker::default(), books);
        let described = recorder.end();

        let numbers = state.volumes.iter().map(|v| v.number).collect::<Vec<_>>();
        assert_eq!(numbers, [1, 3]);
        assert_eq!(state.volumes[0].picked, None);
        assert_eq!(state.volumes[1].picked, Some(0));

        let diagnostics = described.diagnostics();
        let messages = diagnostics.iter().map(|d| d.message()).collect::<Vec<_>>();
        assert_eq!(
            messages,
            [
                "Skipped, no volume number in the name",
                "Several numbers in the name (2, 3), using volume 3",
            ]
        );
        assert!(
            diagnostics
                .iter()
                .all(|d| d.severity() == Severity::Warning)
        );
        assert_eq!(diagnostics[0].file(), Some("in/Extras"));
    }

    #[test]
    fn non_interactive_needs_name_and_picks() {
        let mut state = State::default();
        state.names.insert("Chapter 1".to_owned());
        state.names.insert("Chapter 1 fix".to_owned());

        state.volumes.push(Volume {
            number: 1,
            books: vec![
                Rc::new(book("in", "Chapter 1", 2)),
                Rc::new(book("in", "Chapter 1 fix", 3)),
            ],
            picked: None,
        });

        let recorder = Recorder::new();
        assert!(!check_picks(&recorder, &state));
        let described = recorder.end();

        let diagnostics = described.diagnostics();
        let messages = diagnostics.iter().map(|d| d.message()).collect::<Vec<_>>();
        assert_eq!(
            messages,
            [
                "The series has no name",
                "Volume 001 has more than one match"
            ]
        );
        assert!(diagnostics.iter().all(|d| d.severity() == Severity::Error));
        assert_eq!(
            diagnostics[1].hints(),
            ["use something like `-p 1=0` to pick one"]
        );

        state.name = Some("Series".to_owned());
        state.volumes[0].picked = Some(1);

        let recorder = Recorder::new();
        assert!(check_picks(&recorder, &state));
        assert!(recorder.end().diagnostics().is_empty());
    }

    #[test]
    fn refuses_to_write_outside_of_out() {
        let mut state = State::default();

        state.volumes.push(Volume {
            number: 1,
            books: vec![Rc::new(book("in", "Chapter 1", 2))],
            picked: Some(0),
        });

        let opts = opts(&["--dry-run", "--out", "out"]);
        let recorder = Recorder::new();
        let result = write_volumes(&recorder, &opts, &state, "../escape");
        let described = recorder.end();

        let error = result.unwrap_err();
        assert_eq!(error.to_string(), "1 volume failed");

        let task = described
            .group("writing (dry run)")
            .task("../escape 001.cbz");
        assert_eq!(task.outcome(), Outcome::Failed);
        assert_eq!(
            task.error(),
            Some("Refusing to write \"../escape 001\" outside of out")
        );
        assert!(described.results().is_empty());
    }

    /// The books of an archive with a page at each of `paths`.
    fn archived(path: &str, paths: &[&str]) -> BTreeMap<BookLocation, Book> {
        let pages = paths
            .iter()
            .map(|path| Page {
                path: RelativePathBuf::from(*path),
                metadata: PageMetadata { size: 100 },
                ext: "jpg",
            })
            .collect();

        archive_books(Path::new(path), Archive::Zip, pages)
    }

    /// Folders which are given directly.
    fn given(dirs: &[&str]) -> BTreeMap<BookLocation, Book> {
        dirs.iter()
            .map(|dir| {
                let dir = PathBuf::from(dir);
                let book = directory_book(&dir, &dir).unwrap();
                (BookLocation::Directory { dir }, book)
            })
            .collect()
    }

    fn grouped(args: &[&str], books: BTreeMap<BookLocation, Book>) -> State {
        let opts = opts(args);
        let mut picker = Picker::default();

        for pick in &opts.pick {
            picker.parse(pick).unwrap();
        }

        let recorder = Recorder::new();
        let state = group_books(&recorder, &opts, &picker, books);
        recorder.end();
        state
    }

    fn labels(state: &State) -> Vec<&str> {
        state
            .volumes
            .iter()
            .flat_map(|v| v.books.iter().map(|b| b.label.as_str()))
            .collect()
    }

    #[test]
    fn directory_labels() {
        let label = |from: &str, dir: &str| {
            let book = directory_book(Path::new(from), Path::new(dir)).unwrap();
            (book.label, book.name, book.number)
        };

        assert_eq!(
            label("n/Chapter 1 fix", "n/Chapter 1 fix"),
            ("Chapter 1 fix".to_owned(), String::new(), Some(1))
        );
        assert_eq!(
            label("n", "n/Chapter 1"),
            ("Chapter 1".to_owned(), "Chapter 1".to_owned(), Some(1))
        );
        assert_eq!(
            label("n", "n/raw/Chapter 1"),
            (
                "raw/Chapter 1".to_owned(),
                "raw/Chapter 1".to_owned(),
                Some(1)
            )
        );
    }

    #[test]
    fn archive_labels() {
        let describe = |paths: &[&str]| {
            archived("n/Chapter 1 fix.zip", paths)
                .into_values()
                .map(|b| (b.label, b.name, b.number))
                .collect::<Vec<_>>()
        };

        let root = ("Chapter 1 fix".to_owned(), String::new(), Some(1));

        assert_eq!(describe(&["1.jpg", "2.jpg"]), std::slice::from_ref(&root));
        assert_eq!(
            describe(&["pages/1.jpg"]),
            [(
                "Chapter 1 fix/pages".to_owned(),
                "pages".to_owned(),
                Some(1)
            )]
        );
        assert_eq!(
            describe(&["1.jpg", "Chapter 2/1.jpg", "Chapter 3/1.jpg"]),
            [
                root,
                (
                    "Chapter 1 fix/Chapter 2".to_owned(),
                    "Chapter 2".to_owned(),
                    Some(2)
                ),
                (
                    "Chapter 1 fix/Chapter 3".to_owned(),
                    "Chapter 3".to_owned(),
                    Some(3)
                ),
            ]
        );
    }

    #[test]
    fn labels_are_picked_and_filtered_by() {
        let folders = || given(&["n/Chapter 1", "n/Chapter 1 fix"]);

        let archives = |page: &str| {
            let mut books = archived("n/Chapter 1.zip", &[page]);
            books.extend(archived("n/Chapter 1 fix.zip", &[page]));
            books
        };

        let sources: [&dyn Fn() -> _; 3] = [&folders, &|| archives("1.jpg"), &|| {
            archives("Chapter 1/1.jpg")
        }];

        for books in sources {
            for pick in ["fix", "/fix/", "/fix/=last"] {
                let state = grouped(&["-p", pick], books());
                assert_eq!(state.volumes.len(), 1);
                assert_eq!(state.volumes[0].books.len(), 2);

                let picked = state.volumes[0].selected().unwrap();
                assert!(picked.label.contains("fix"), "{pick}: {}", picked.label);
            }

            let state = grouped(&["-i", "fix"], books());
            assert!(matches!(labels(&state)[..], [a] if a.contains("fix")));

            let state = grouped(&["-e", "/fix/"], books());
            assert!(matches!(labels(&state)[..], [a] if !a.contains("fix")));

            let state = grouped(&["-i", "Ch..ter"], books());
            assert_eq!(labels(&state).len(), 2);
        }
    }

    #[test]
    fn labels_are_not_series_names() {
        let mut books = given(&["n/Chapter 1"]);
        books.extend(archived("n/Chapter 2.zip", &["1.jpg"]));
        assert!(grouped(&[], books).names.is_empty());

        let state = grouped(&[], archived("n/Chapter 1.zip", &["Series/1.jpg"]));
        assert!(state.names.iter().eq(["Series"]));
    }

    #[test]
    fn unresolved_picks_show_labels() {
        let mut state = grouped(&[], given(&["n/Chapter 1", "n/Chapter 1 fix"]));
        state.name = Some("Series".to_owned());

        let recorder = Recorder::new();
        assert!(!check_picks(&recorder, &state));
        let described = recorder.end();

        let diagnostics = described.diagnostics();
        let notes = diagnostics[0].notes();
        assert!(notes[0].starts_with("0: \"Chapter 1\" ("), "{notes:?}");
        assert!(notes[1].starts_with("1: \"Chapter 1 fix\" ("), "{notes:?}");
    }

    #[test]
    fn natural_order() {
        let ordered: &[&[&str]] = &[
            // Unpadded.
            &["1.jpg", "2.jpg", "9.jpg", "10.jpg", "11.jpg", "100.jpg"],
            // Padded.
            &["001.jpg", "002.jpg", "010.jpg", "100.jpg"],
            // Mixed, where equal numbers are ordered by their bytes.
            &["0", "00", "01.jpg", "1.jpg", "002.jpg", "3.jpg", "010.jpg"],
            // Numbers are compared before what follows them.
            &["1a", "01b", "1b"],
            &["page", "page2", "page10", "page10a", "pages"],
            &["ch2/p10", "ch10/p2"],
            // Longer than any integer type.
            &[
                "p99999999999999999999999999999999999999998",
                "p99999999999999999999999999999999999999999",
                "p000100000000000000000000000000000000000000000",
            ],
        ];

        for names in ordered {
            for (i, a) in names.iter().enumerate() {
                for (j, b) in names.iter().enumerate() {
                    let actual = natural_cmp(a.as_bytes(), b.as_bytes());
                    assert_eq!(actual, i.cmp(&j), "{a} <=> {b}");
                }
            }
        }
    }

    #[test]
    fn archive_pages_are_in_natural_order() {
        let books = archived("n/Chapter 1.zip", &["10.jpg", "2.jpg", "1.jpg"]);
        let pages = books
            .values()
            .flat_map(|b| b.pages.iter().map(|p| p.path.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(pages, ["1.jpg", "2.jpg", "10.jpg"]);
    }

    /// Where `path` is, in a filesystem where `.` and `..` are all that make
    /// two spellings differ.
    fn placed(path: &Path) -> PathBuf {
        let mut out = PathBuf::new();

        for c in path.components() {
            match c {
                Component::CurDir => {}
                Component::ParentDir => {
                    out.pop();
                }
                c => out.push(c),
            }
        }

        out
    }

    #[test]
    fn overlapping_inputs_count_pages_once() {
        let folder = "n/Chapter 1 fix";

        for inputs in [
            [folder, folder],
            [folder, "n/../n/Chapter 1 fix"],
            ["n", folder],
        ] {
            let inputs = inputs.map(PathBuf::from);
            let files = inputs
                .iter()
                .flat_map(|input| {
                    let dir = if input == Path::new("n") {
                        Path::new(folder)
                    } else {
                        input
                    };

                    ["1.jpg", "2.jpg"].map(|page| (input, dir.join(page), "jpg"))
                })
                .collect::<Vec<_>>();

            let books = directory_books(&files, |path| Ok((placed(path), 100))).unwrap();
            let pages = books.values().map(|b| b.pages.len()).collect::<Vec<_>>();
            assert_eq!(pages, [2], "{inputs:?}");
        }
    }

    #[test]
    fn overlapping_inputs_read_archives_once() {
        let archives = ["n/1.zip", "n/./../n/1.zip", "n/2.zip"]
            .map(|path| (PathBuf::from(path), Archive::Zip))
            .to_vec();

        let paths = unique_archives(archives, placed)
            .into_iter()
            .map(|(path, _)| path)
            .collect::<Vec<_>>();

        assert_eq!(paths, [Path::new("n/1.zip"), Path::new("n/2.zip")]);
    }

    #[test]
    fn titles_separate_the_name_from_the_number() {
        for (name, title) in [("X", "X 1"), ("Books & 2", "Books &amp; 2 1"), ("", "1")] {
            let volume = Volume {
                number: 1,
                books: Vec::new(),
                picked: None,
            };

            let info = config_info(&opts(&[]), name, &volume, &book("in", "Chapter 1", 1)).unwrap();
            assert!(info.contains(&format!("<Title>{title}</Title>")), "{info}");
        }
    }

    #[test]
    fn dots_without_numbers_are_patterns() {
        for s in ["Ch..ter", "Ch..", "..ter", "Ch..=ter", "..=ter"] {
            assert!(matches!(s.parse(), Ok(Pat::Regex(..))), "{s}");
        }

        for s in ["1..ter", "Ch..2", "1..=ter", "1..=", "99999999999.."] {
            assert!(s.parse::<Pat>().is_err(), "{s}");
        }

        assert!(matches!("..".parse(), Ok(Pat::Full)));
        assert!(matches!("1..".parse(), Ok(Pat::RangeOpen(1))));
        assert!(matches!("..5".parse(), Ok(Pat::RangeTo(5))));
        assert!(matches!("..=5".parse(), Ok(Pat::RangeToInclusive(5))));
        assert!(matches!("1..5".parse(), Ok(Pat::Range(1, 5))));
        assert!(matches!("1..=5".parse(), Ok(Pat::RangeInclusive(1, 5))));
    }
}
