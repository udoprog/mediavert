use core::cmp::Ordering;
use core::fmt::{self, Write as _};
use core::mem;
use core::str::FromStr;

use std::borrow::Cow;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use archive::Archive;
use archive::walk::Walk;
use clap::Parser;
use fanfare::{Diagnostic, List, Scope, Text};
use language_tags::LanguageTag;
use regex::Regex;
use relative_path::RelativePathBuf;
use terrarium::{File, Filesystem, OpenOptions};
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
    /// Output directory to write to [default: .]. If this is given and is below
    /// a searched path it is left out, unless it or a directory inside of it is
    /// itself given as a path.
    ///
    /// Where it is searched, a .cbz which this run would write is not used as a
    /// source if its volume has another one. Without another one it is left as
    /// it is, also with --force.
    #[arg(long)]
    out: Option<PathBuf>,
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
    /// Non-interactive mode: errors out if a choice is required. An input which
    /// cannot be read is skipped, and is an error once the rest is written.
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
    volume_digits: u8,
    /// Directories and archives to convert. Symlinks to files are followed, but
    /// symlinks to directories are only if they are given here.
    #[arg(default_value = ".")]
    path: Vec<PathBuf>,
}

impl Bookvert {
    fn out_dir(&self) -> &Path {
        self.out.as_deref().unwrap_or(Path::new("."))
    }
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

        if let Some(p) = p.strip_prefix('/') {
            let (re, rest) = split_regex(p).context(Message::MissingRegexEnd)?;
            let rest = rest.trim();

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
            let Some((from, to)) = p.split_at_checked(i) else {
                continue;
            };

            let Some(to) = to.strip_prefix('=') else {
                continue;
            };

            if from.ends_with("..") && to.trim_start().starts_with(|c: char| c.is_ascii_digit()) {
                continue;
            }

            if let Ok(Some(from)) = Pat::parse_range(from) {
                let to = to.trim().parse()?;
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

/// Splits `s`, which follows the '/' opening a regex, at the '/' closing it,
/// skipping escaped characters.
fn split_regex(s: &str) -> Option<(&str, &str)> {
    let mut escaped = false;

    s.split_once(|c| {
        let is_end = c == '/' && !escaped;
        escaped = c == '\\' && !escaped;
        is_end
    })
}

/// Splits pick predicates on commas, except for commas inside of a `/regex/`
/// which starts a predicate or follows its '='.
fn split_predicates(input: &str) -> Result<Vec<&str>> {
    let mut regex_may_open = true;
    let mut in_regex = false;
    let mut escaped = false;

    let out = input
        .split(|c: char| {
            if in_regex {
                in_regex = c != '/' || escaped;
                escaped = c == '\\' && !escaped;
                return false;
            }

            in_regex = c == '/' && regex_may_open;

            if !c.is_whitespace() {
                regex_may_open = matches!(c, ',' | '=');
            }

            c == ','
        })
        .collect();

    if in_regex {
        return Err(Error::from(Message::MissingRegexEnd));
    }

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
pub fn entry(scope: &Scope, fs: &Filesystem, opts: &Bookvert) -> Result<()> {
    let mut picker = Picker::default();

    for pat in &opts.pick {
        picker
            .parse(pat)
            .with_context(|| Message::ParsingPickPredicate(pat.clone()))?;
    }

    let mut unreadable = Unreadable::new(fs);

    let step = scope.step("scanning");
    let books = scan(&step, fs, &opts.path, opts.out.as_deref(), &mut unreadable);
    step.ok();

    let unreadable = unreadable.places.len();

    let step = scope.step("grouping");
    let mut state = group_books(&step, fs, opts, &picker, books);
    step.ok();

    if state.volumes.is_empty() {
        scope.warning("No books found or matched");
        return outcome(0, unreadable);
    }

    scope
        .step("picking")
        .run(|scope| pick(scope, opts, &mut state))?;

    let volume_name = state.name.as_deref().context(Message::MissingVolumeName)?;
    let failed = write_volumes(scope, fs, opts, &state, volume_name)?;
    outcome(failed, unreadable)
}

/// The result of a run in which this many volumes could not be written, and
/// this many inputs could not be read.
fn outcome(failed: usize, unreadable: usize) -> Result<()> {
    let mut failures = Vec::new();

    if failed > 0 {
        failures.push(format!("{failed} {} failed", plural(failed, "volume")));
    }

    if unreadable > 0 {
        let inputs = plural(unreadable, "input");
        failures.push(format!("{unreadable} {inputs} could not be read"));
    }

    if failures.is_empty() {
        return Ok(());
    }

    Err(Error::from(Message::Failures(failures.join(", "))))
}

/// Where the inputs are which could not be read.
struct Unreadable<'a> {
    fs: &'a Filesystem,
    places: HashSet<PathBuf>,
}

impl<'a> Unreadable<'a> {
    fn new(fs: &'a Filesystem) -> Self {
        Self {
            fs,
            places: HashSet::new(),
        }
    }

    /// Returns `false` if `path` is known already, since inputs may overlap.
    fn insert(&mut self, path: &Path) -> bool {
        self.places.insert(place(self.fs, path))
    }

    fn report(&mut self, scope: &Scope, path: &Path, message: impl fmt::Display) {
        if self.insert(path) {
            scope.emit(Diagnostic::error(message).file(path.display()));
        }
    }
}

/// Where `path` is, however it is written.
fn place(fs: &Filesystem, path: &Path) -> PathBuf {
    fs.canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// The directory `out` if it is strictly below the input `from_path`, spelled
/// as when walking that. It holds what earlier runs wrote, so it is only
/// searched if it, or a directory inside of it, is one of the `paths`.
fn output_below(
    fs: &Filesystem,
    from_path: &Path,
    paths: &[PathBuf],
    out: &Path,
) -> Option<PathBuf> {
    let canonical_dir = |path: &Path| fs.canonicalize(path).ok().filter(|path| fs.is_dir(path));

    let out = canonical_dir(out)?;
    let below = out.strip_prefix(canonical_dir(from_path)?).ok()?;

    if paths
        .iter()
        .filter_map(|path| canonical_dir(path))
        .any(|path| path.starts_with(&out))
    {
        return None;
    }

    Some(from_path.join(below))
}

/// An image which was found through the path `input`.
struct Image<'a> {
    input: &'a Path,
    path: PathBuf,
    ext: &'static str,
    is_link: bool,
}

/// Finds the books in `paths`, from directories of images and from archives,
/// leaving out the output directory `out` if it is given and below them.
fn scan(
    scope: &Scope,
    fs: &Filesystem,
    paths: &[PathBuf],
    out: Option<&Path>,
    unreadable: &mut Unreadable<'_>,
) -> BTreeMap<BookLocation, Book> {
    let mut images = Vec::new();
    let mut archives = Vec::new();
    let mut linked_archives = Vec::new();
    let mut noted = false;

    for from_path in paths {
        scope.activity(from_path.display());

        let pruned = out.and_then(|out| output_below(fs, from_path, paths, out));

        if let Some(path) = &pruned
            && !noted
        {
            scope.note(format_args!(
                "Left out {}, the output directory, which is only searched if it is given as a path",
                path.display()
            ));

            noted = true;
        }

        let walk = Walk::new(fs, from_path, |entry| {
            pruned.as_deref() == Some(entry.path())
        });

        for p in walk {
            let entry = match p {
                Ok(entry) => entry,
                Err(e) => {
                    let message = format_args!("Cannot read: {}", e.io_error());
                    unreadable.report(scope, e.path(), message);
                    continue;
                }
            };

            let ty = entry.file_type();
            let is_link = entry.is_symlink();

            if ty.is_symlink() && entry.depth() > 0 {
                match fs.metadata(entry.path()) {
                    Ok(m) if m.is_dir() => {
                        let diagnostic = Diagnostic::warning("Skipped, a symlink to a directory");
                        scope.emit(diagnostic.file(entry.path().display()));
                        continue;
                    }
                    Ok(m) if !m.is_file() => continue,
                    // One which can't be followed fails once it is read, if it
                    // is named like a page or an archive.
                    _ => {}
                }
            } else if !ty.is_file() {
                continue;
            }

            let path = entry.into_path();

            if let Some(archive) = path
                .extension()
                .and_then(|e| Archive::from_ext(e.to_str()?))
            {
                if is_link {
                    linked_archives.push((path, archive));
                } else {
                    archives.push((path, archive));
                }

                continue;
            }

            let Some(ext) = path.extension().and_then(OsStr::to_str).and_then(as_ext) else {
                continue;
            };

            images.push(Image {
                input: from_path,
                path,
                ext,
                is_link,
            });
        }
    }

    scope.clear_activity();

    let mut books = directory_books(
        scope,
        images,
        |path| Ok((fs.canonicalize(path)?, fs.metadata(path)?.len())),
        |path| fs.canonicalize(path),
        unreadable,
    );

    // A file is preferred over the links to it.
    archives.append(&mut linked_archives);
    let archives = unique_archives(archives, |path| place(fs, path));
    let total = archives.len();

    for (n, (archive_path, archive)) in archives.into_iter().enumerate() {
        scope.progress(n, total);

        // A broken archive fails its own step, and the others are still read.
        let result = scope
            .step(format_args!("reading {}", archive_path.display()))
            .run(|scope| read_archive(scope, fs, &archive_path, archive, &mut books));

        if result.is_err() {
            unreadable.insert(&archive_path);
        }
    }

    scope.clear_progress();
    scope.result(format_args!(
        "{} {}",
        books.len(),
        plural(books.len(), "book")
    ));
    books
}

/// Builds the books of the directories which `images` are in. `stat` says where
/// a file is and how large it is, so that one which is found again, through an
/// overlapping input or a symlink, is only a page once. `resolve` gives the
/// canonical path of a directory.
///
/// A directory with a page which can't be read has no book, since that would be
/// incomplete.
fn directory_books(
    scope: &Scope,
    mut images: Vec<Image<'_>>,
    mut stat: impl FnMut(&Path) -> io::Result<(PathBuf, u64)>,
    resolve: impl Fn(&Path) -> io::Result<PathBuf>,
    unreadable: &mut Unreadable<'_>,
) -> BTreeMap<BookLocation, Book> {
    // A file is preferred over the links to it.
    images.sort_by(|a, b| {
        let by_link = a.is_link.cmp(&b.is_link);
        let by_input = by_link.then_with(|| a.input.cmp(b.input));

        by_input.then_with(|| {
            natural_cmp(
                a.path.as_os_str().as_encoded_bytes(),
                b.path.as_os_str().as_encoded_bytes(),
            )
        })
    });

    let mut books = BTreeMap::<BookLocation, Book>::new();
    // Where each page is, and if it was found through a link.
    let mut seen = HashMap::<PathBuf, bool>::new();
    // Directories without a book, which have been reported.
    let mut skipped = HashSet::new();
    let mut left_out = BTreeMap::<PathBuf, usize>::new();

    for image in images {
        let from = &image.path;

        let Some(dir) = from.parent() else {
            continue;
        };

        if skipped.contains(dir) {
            continue;
        }

        let Some(path) = from.file_name().and_then(OsStr::to_str) else {
            let diagnostic = Diagnostic::warning("Skipped, the name is not UTF-8");
            scope.emit(diagnostic.file(from.display()));
            continue;
        };

        let (place, size) = match stat(from) {
            Ok(stat) => stat,
            Err(e) => {
                let message = format_args!("Cannot read page, skipping its directory: {e}");
                unreadable.report(scope, from, message);
                skipped.insert(dir.to_owned());
                continue;
            }
        };

        if let Some(&seen_as_link) = seen.get(&place) {
            if image.is_link && !seen_as_link {
                let count = left_out.entry(dir.to_owned()).or_default();
                *count = count.saturating_add(1);
            }

            continue;
        }

        let location = BookLocation::Directory {
            dir: dir.to_owned(),
        };

        let book = match books.entry(location) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => match directory_book(image.input, dir, &resolve) {
                Ok(book) => e.insert(book),
                Err(reason) => {
                    let diagnostic = Diagnostic::warning(format_args!("Skipped, {reason}"));
                    scope.emit(diagnostic.file(dir.display()));
                    skipped.insert(dir.to_owned());
                    continue;
                }
            },
        };

        seen.insert(place, image.is_link);

        book.pages.push(Page {
            path: RelativePathBuf::from(path),
            metadata: PageMetadata { size },
            ext: image.ext,
        });
    }

    books.retain(|location, _| match location {
        BookLocation::Directory { dir } => !skipped.contains(dir),
        BookLocation::Archive { .. } => true,
    });

    for book in books.values_mut() {
        // Pages which are links come last.
        sort_pages(&mut book.pages);
    }

    for (dir, count) in left_out {
        if skipped.contains(&dir) {
            continue;
        }

        let pages = plural(count, "page");
        let message = format!("Left out {count} {pages}, symlinks to files which are also found");
        scope.emit(Diagnostic::warning(message).file(dir.display()));
    }

    books
}

fn sort_pages(pages: &mut [Page]) {
    pages.sort_by(|a, b| natural_cmp(a.path.as_str().as_bytes(), b.path.as_str().as_bytes()));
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

/// Builds the book of the pages in `dir`, found through the input `from_path`,
/// or says why it can't be one. `resolve` gives the canonical path of a
/// directory, which has the name of one given as `.` or `..`.
fn directory_book(
    from_path: &Path,
    dir: &Path,
    resolve: impl Fn(&Path) -> io::Result<PathBuf>,
) -> Result<Book, &'static str> {
    const NOT_UTF8: &str = "the name is not UTF-8";

    let Ok(name) = dir.strip_prefix(from_path) else {
        return Err("give the directory an image is in instead of the image");
    };

    let name = RelativePathBuf::from_path(name).map_err(|_| NOT_UTF8)?;

    let resolved;

    let dir_name = match dir.file_name() {
        Some(dir_name) => dir_name,
        None => {
            resolved = resolve(dir).unwrap_or_default();
            resolved.file_name().ok_or("the directory has no name")?
        }
    };

    let dir_name = dir_name.to_str().ok_or(NOT_UTF8)?;
    let (number, numbers) = volume_number(dir_name);

    let label = if name.as_str().is_empty() {
        dir_name
    } else {
        name.as_str()
    };

    Ok(Book {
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
    fs: &Filesystem,
    archive_path: &Path,
    archive: Archive,
    books: &mut BTreeMap<BookLocation, Book>,
) -> Result<(), archive::Error> {
    let mut pages = Vec::new();
    let mut skipped = Vec::new();

    let result = archive.enumerate(
        fs,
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
    sort_pages(&mut pages);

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
/// settles the series name if there is only one, and picks a book for each
/// volume where `picker` says which.
fn group_books(
    scope: &Scope,
    fs: &Filesystem,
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

        if let (Some(number), [_, _, ..]) = (book.number, book.numbers.as_slice()) {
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
        state.volumes.push(Volume {
            number,
            books,
            picked: None,
        });
    }

    let mut names = state.names.iter();

    state.name = match (&opts.name, names.next(), names.next()) {
        (Some(name), ..) => Some(name.clone()),
        (None, Some(name), None) => Some(name.clone()),
        _ => None,
    };

    leave_out_outputs(scope, fs, opts, &mut state);

    for volume in &mut state.volumes {
        volume.picked = match volume.books.len() {
            1 => Some(0),
            _ => picker.pick(volume),
        };
    }

    let count = state.volumes.len();
    scope.result(format_args!("{count} {}", plural(count, "volume")));
    state
}

/// The number of digits to write volume numbers with.
fn volume_digits(opts: &Bookvert, volumes: &[Volume]) -> usize {
    if opts.volume_digits != 0 {
        return usize::from(opts.volume_digits);
    }

    count_digits(volumes.iter().map(|v| v.number).max().unwrap_or(0) as usize)
}

/// The number of digits `n` is written with.
fn count_digits(n: usize) -> usize {
    n.checked_ilog10()
        .map_or(1, |n| (n as usize).saturating_add(1))
}

/// The name of the file a volume is written to, without its extension.
fn output_name(name: &str, number: u32, digits: usize) -> String {
    format!("{name} {number:0digits$}")
}

/// The path of the .cbz archive `file_name` in the output directory, or `None`
/// if that is outside of it.
fn output_path(opts: &Bookvert, file_name: &str) -> Option<PathBuf> {
    // The name may contain separators, which places the file in a
    // subdirectory, but it must never leave --out.
    if !Path::new(file_name)
        .components()
        .all(|part| matches!(part, Component::Normal(..)))
    {
        return None;
    }

    let mut target = opts.out_dir().join(file_name);
    target.add_extension("cbz");
    Some(target)
}

/// The place of a directory entry, which for a symlink is that of the link
/// and not of what it points at.
fn entry_place(fs: &Filesystem, path: &Path) -> Option<PathBuf> {
    if !fs.symlink_metadata(path).ok()?.is_symlink() {
        return fs.canonicalize(path).ok();
    }

    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };

    Some(fs.canonicalize(parent).ok()?.join(path.file_name()?))
}

/// The files which volumes are written to, as far as they exist already.
struct Outputs<'a> {
    fs: &'a Filesystem,
    volumes: HashMap<PathBuf, u32>,
}

impl<'a> Outputs<'a> {
    fn new(fs: &'a Filesystem, opts: &Bookvert, name: &str, volumes: &[Volume]) -> Self {
        let digits = volume_digits(opts, volumes);

        let volumes = volumes
            .iter()
            .filter_map(|volume| {
                let target = output_path(opts, &output_name(name, volume.number, digits))?;
                Some((entry_place(fs, &target)?, volume.number))
            })
            .collect();

        Self { fs, volumes }
    }

    /// The number of the volume which is written to the file `book` is read
    /// from.
    fn volume_of(&self, book: &Book) -> Option<u32> {
        if self.volumes.is_empty() || !matches!(book.source.kind, BookSourceType::Archive(..)) {
            return None;
        }

        let path = &book.source.path;

        [self.fs.canonicalize(path).ok(), entry_place(self.fs, path)]
            .iter()
            .flatten()
            .find_map(|place| self.volumes.get(place))
            .copied()
    }
}

/// Leaves out the archives which are to be written, and are there since an
/// earlier run. One which is all there is of its volume is kept, and that
/// volume is done.
fn leave_out_outputs(scope: &Scope, fs: &Filesystem, opts: &Bookvert, state: &mut State) {
    let Some(name) = &state.name else {
        return;
    };

    let outputs = Outputs::new(fs, opts, name, &state.volumes);
    let mut left_out = HashSet::new();

    for volume in &mut state.volumes {
        let number = volume.number;

        // A number in the series name can group the output of another volume
        // into this one. What was written by a run has no directories, so
        // others are kept for the volumes which are inside of them.
        volume.books.retain(|book| {
            let is_other =
                book.name.is_empty() && outputs.volume_of(book).is_some_and(|n| n != number);

            if is_other {
                left_out.insert(book.source.path.clone());
            }

            !is_other
        });

        let is_own = |book: &Rc<Book>| outputs.volume_of(book) == Some(number);

        if volume.books.iter().all(is_own) {
            volume.books.truncate(1);
            continue;
        }

        volume.books.retain(|book| {
            let is_own = is_own(book);

            if is_own {
                left_out.insert(book.source.path.clone());
            }

            !is_own
        });
    }

    state.volumes.retain(|volume| !volume.books.is_empty());

    if !left_out.is_empty() {
        let count = left_out.len();

        scope.note(format_args!(
            "Left out {count} {} in {}, which this run writes from other sources",
            plural(count, "archive"),
            opts.out_dir().display()
        ));
    }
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

/// Writes the picked book of each volume, as a task of its own, and returns how
/// many failed.
fn write_volumes(
    scope: &Scope,
    fs: &Filesystem,
    opts: &Bookvert,
    state: &State,
    volume_name: &str,
) -> Result<usize> {
    let digits = volume_digits(opts, &state.volumes);
    let outputs = Outputs::new(fs, opts, volume_name, &state.volumes);

    // Volumes which are written, and not just left as they are.
    let written = state
        .volumes
        .iter()
        .filter(|volume| {
            volume
                .selected()
                .is_some_and(|book| outputs.volume_of(book) != Some(volume.number))
        })
        .map(|volume| volume.number)
        .collect::<HashSet<_>>();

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

        let file_name = output_name(volume_name, volume.number, digits);
        let task = group.task(format_args!("{file_name}.cbz"));
        let output_of = outputs.volume_of(book);

        if output_of == Some(volume.number) {
            task.skip("already done, it is its own source");
            continue;
        }

        // Without `--force` that volume is not replaced.
        let replaced = output_of.filter(|number| opts.force && written.contains(number));

        if task
            .run(|scope| {
                if let Some(number) = replaced {
                    return Err(Error::from(Message::SourceIsOutput {
                        path: book.source.path.clone(),
                        number,
                    }));
                }

                write_volume(scope, fs, opts, volume_name, volume, book, &file_name)
            })
            .is_err()
        {
            failed = failed.saturating_add(1);
        }
    }

    Ok(failed)
}

/// Writes `book` as the .cbz archive `file_name` in the output directory.
fn write_volume(
    scope: &Scope,
    fs: &Filesystem,
    opts: &Bookvert,
    volume_name: &str,
    volume: &Volume,
    book: &Book,
    file_name: &str,
) -> Result<()> {
    let target = output_path(opts, file_name).with_context(|| Message::OutsideOutput {
        name: escape(file_name).into_owned(),
        out: opts.out_dir().to_owned(),
    })?;

    let source = book.source.path.display();
    scope.activity(&source);

    let comic_info = config_info(opts, volume_name, volume, book).context(Message::ComicInfo)?;
    scope.output(&comic_info);

    if fs.exists(&target) && !opts.force {
        scope.skip_task("already exists, pass `--force` to overwrite it");
        return Ok(());
    }

    let missing;
    let size;
    let mut part = None;

    if opts.dry_run {
        let (sink, m) = write_book(CountingSink::default(), &comic_info, fs, book)?;
        missing = m;
        size = sink.len;
    } else {
        if let Some(parent) = target.parent() {
            fs.create_dir_all(parent)
                .with_context(|| Message::CreatingParentDir(parent.to_owned()))?;
        }

        let p = PartFile::create(fs, &target)?;
        let out = BufWriter::new(StickyWriter::new(&p.file));
        let (w, m) = write_book(out, &comic_info, fs, book)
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
fn write_book<'a, W>(
    out: W,
    comic_info: &str,
    fs: &Filesystem,
    book: &'a Book,
) -> Result<(W, Vec<&'a Page>)>
where
    W: Write + Seek,
{
    let mut w = ZipWriter::new(out);

    match write_entries(&mut w, comic_info, fs, book) {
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
    fs: &Filesystem,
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
    let page_digits = count_digits(book.pages.len());

    let mut err = None::<ZipError>;
    let mut contents = Vec::new();

    book.read(fs, &mut |e| {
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
        self.pos = self
            .pos
            .checked_add(buf.len() as u64)
            .ok_or_else(|| io::Error::from(io::ErrorKind::FileTooLarge))?;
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

/// A writer which keeps failing once a write, seek or flush has failed.
///
/// Finishing an archive drops the zip writer if it fails, which finalizes it
/// again from the wrong position. Should writing work by then, zip trips a
/// debug assertion.
struct StickyWriter<W> {
    inner: W,
    failed: Option<io::ErrorKind>,
}

impl<W> StickyWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            failed: None,
        }
    }

    fn run<T>(&mut self, f: impl FnOnce(&mut W) -> io::Result<T>) -> io::Result<T> {
        if let Some(kind) = self.failed {
            return Err(io::Error::from(kind));
        }

        f(&mut self.inner).inspect_err(|e| {
            // An interrupted call is retried by the caller, so latching it
            // would make that loop forever.
            if e.kind() != io::ErrorKind::Interrupted {
                self.failed = Some(e.kind());
            }
        })
    }
}

impl<W> Write for StickyWriter<W>
where
    W: Write,
{
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.run(|w| w.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.run(W::flush)
    }
}

impl<W> Seek for StickyWriter<W>
where
    W: Seek,
{
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.run(|w| w.seek(pos))
    }
}

/// A temporary file next to a target, which is removed unless committed.
struct PartFile<'a> {
    fs: &'a Filesystem,
    path: PathBuf,
    file: File,
    committed: bool,
}

impl<'a> PartFile<'a> {
    fn create(fs: &'a Filesystem, target: &Path) -> Result<Self> {
        let mut path = target.to_owned();
        path.add_extension("part");

        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);

        let file = fs
            .open_with(&path, &options)
            .with_context(|| Message::CreatingFile(path.clone()))?;

        Ok(Self {
            fs,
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

        self.fs
            .rename(&self.path, target)
            .with_context(|| Message::Renaming {
                from: self.path.clone(),
                to: target.to_owned(),
            })?;

        self.committed = true;
        Ok(())
    }
}

impl Drop for PartFile<'_> {
    fn drop(&mut self) {
        if !self.committed {
            _ = self.fs.remove_file(&self.path);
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

    loop {
        rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric() && c != '#');

        if rest.is_empty() {
            break;
        }

        if let Some(r) = rest.strip_prefix('#') {
            rest = r;
            after_keyword = true;
            continue;
        }

        let after = rest.trim_start_matches(char::is_alphanumeric);
        let token = rest.strip_suffix(after).unwrap_or(rest);
        rest = after;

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
    if !input.contains(|c: char| matches!(c, '"' | '\\') || c.is_whitespace()) {
        return Cow::Borrowed(input);
    }

    let mut escaped = String::from('"');

    for c in input.chars() {
        if matches!(c, '"' | '\\') {
            escaped.push('\\');
        }

        escaped.push(c);
    }

    escaped.push('"');
    Cow::Owned(escaped)
}

/// Escapes special XML characters.
fn xml_escape(input: &str) -> Cow<'_, str> {
    if !input.contains(['&', '<', '>', '"', '\'']) {
        return Cow::Borrowed(input);
    }

    let mut escaped = String::new();

    for c in input.chars() {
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
    use std::io::{self, ErrorKind};
    use std::path::{Component, Path, PathBuf};
    use std::rc::Rc;

    use archive::Archive;
    use clap::Parser;
    use fanfare::Severity;
    use fanfare::testing::{Outcome, Recorder};
    use relative_path::RelativePathBuf;
    use terrarium::{Filesystem, Memory};

    use super::{
        Book, BookLocation, BookSource, BookSourceType, Bookvert, Image, Page, PageMetadata, Pat,
        Picker, State, Unreadable, Volume, archive_books, check_picks, config_info, directory_book,
        directory_books, entry, group_books, natural_cmp, outcome, unique_archives, write_volumes,
    };

    fn empty() -> Filesystem {
        Filesystem::from(Memory::new())
    }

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
    fn predicates_are_split_outside_of_regexes() {
        let split = |s| super::split_predicates(s).ok();

        assert_eq!(split(""), Some(vec![""]));
        assert_eq!(split("1=first,,é"), Some(vec!["1=first", "", "é"]));
        assert_eq!(
            split(r"/a,\/é,/=1, /b,/"),
            Some(vec![r"/a,\/é,/=1", " /b,/"])
        );
        assert_eq!(split(r"1=/a,\\/,2"), Some(vec![r"1=/a,\\/", "2"]));
        assert_eq!(split("a/b,c/"), Some(vec!["a/b", "c/"]));
        assert_eq!(split(r"/a\/"), None);
        assert_eq!(split("/a,b"), None);
    }

    #[test]
    fn regexes_end_at_an_unescaped_slash() {
        assert_eq!(super::split_regex("é/=1/"), Some(("é", "=1/")));
        assert_eq!(super::split_regex(r"a\/b\\/"), Some((r"a\/b\\", "")));
        assert_eq!(super::split_regex(r"a\/"), None);
    }

    #[test]
    fn special_characters_are_escaped() {
        assert_eq!(super::escape("é"), "é");
        assert_eq!(super::escape(r#"é "a\b""#), r#""é \"a\\b\"""#);
        assert_eq!(super::xml_escape("é"), "é");
        assert_eq!(super::xml_escape("é<&>\"'"), "é&lt;&amp;&gt;&quot;&apos;");
    }

    #[test]
    fn volume_digits_are_limited() {
        let parse = |n| Bookvert::try_parse_from(["bookvert", "--volume-digits", n]);

        for n in ["256", "70000", "-1"] {
            assert!(parse(n).is_err(), "{n}");
        }

        let digits = super::volume_digits(&parse("255").ok().unwrap(), &[]);
        assert_eq!(super::output_name("", 7, digits).len(), 256);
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
        let state = group_books(&recorder, &empty(), &opts, &Picker::default(), books);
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
        let result = write_volumes(&recorder, &empty(), &opts, &state, "../escape");
        let described = recorder.end();

        assert_eq!(result.unwrap(), 1);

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

    fn unresolved(path: &Path) -> io::Result<PathBuf> {
        panic!("{} has a name", path.display());
    }

    /// Folders which are given directly.
    fn given(dirs: &[&str]) -> BTreeMap<BookLocation, Book> {
        dirs.iter()
            .map(|dir| {
                let dir = PathBuf::from(dir);
                let book = directory_book(&dir, &dir, unresolved).unwrap();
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
        let state = group_books(&recorder, &empty(), &opts, &picker, books);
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
            let book = directory_book(Path::new(from), Path::new(dir), unresolved).unwrap();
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

    fn image(input: &Path, path: PathBuf, is_link: bool) -> Image<'_> {
        Image {
            input,
            path,
            ext: "jpg",
            is_link,
        }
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
            let images = inputs
                .iter()
                .flat_map(|input| {
                    let dir = if input == Path::new("n") {
                        Path::new(folder)
                    } else {
                        input
                    };

                    ["1.jpg", "2.jpg"].map(|page| image(input, dir.join(page), false))
                })
                .collect::<Vec<_>>();

            let recorder = Recorder::new();
            let books = directory_books(
                &recorder,
                images,
                |path| Ok((placed(path), 100)),
                unresolved,
                &mut Unreadable::new(&empty()),
            );
            assert!(recorder.end().diagnostics().is_empty());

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

    #[test]
    fn unnamed_directories_are_resolved() {
        let input = Path::new(".");
        let resolve = |_: &Path| Ok(PathBuf::from("/books/Chapter 3"));

        let book = directory_book(input, input, resolve).unwrap();
        assert_eq!(book.label, "Chapter 3");
        assert_eq!(book.name, "");
        assert_eq!(book.number, Some(3));

        // Those below have a name of their own.
        let book = directory_book(input, Path::new("./Chapter 1"), unresolved).unwrap();
        assert_eq!(book.label, "Chapter 1");
        assert_eq!(book.name, "Chapter 1");

        assert!(directory_book(input, input, |_| Ok(PathBuf::from("/"))).is_err());
    }

    #[test]
    fn files_are_preferred_over_links() {
        let input = Path::new("n");
        let targets = [("n/1 a/2.jpg", "n/2 b/2.jpg"), ("n/1 a/3.jpg", "x/3.jpg")];

        let images = vec![
            image(input, PathBuf::from("n/1 a/2.jpg"), true),
            image(input, PathBuf::from("n/1 a/3.jpg"), true),
            image(input, PathBuf::from("n/1 a/10.jpg"), false),
            image(input, PathBuf::from("n/2 b/2.jpg"), false),
        ];

        let recorder = Recorder::new();
        let books = directory_books(
            &recorder,
            images,
            |path| {
                let target = targets.iter().find(|(link, _)| Path::new(link) == path);
                Ok((target.map_or(path, |(_, to)| Path::new(to)).to_owned(), 1))
            },
            unresolved,
            &mut Unreadable::new(&empty()),
        );
        let described = recorder.end();

        let pages = books
            .values()
            .map(|b| b.pages.iter().map(|p| p.path.as_str()).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        assert_eq!(pages, [vec!["3.jpg", "10.jpg"], vec!["2.jpg"]]);

        let diagnostics = described.diagnostics();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].file(), Some("n/1 a"));
        assert!(diagnostics[0].message().starts_with("Left out 1 page,"));
    }

    #[test]
    fn directories_with_an_unreadable_page_have_no_book() {
        let input = Path::new("n");
        let images = ["n/1/1.jpg", "n/1/2.jpg", "n/1/3.jpg", "n/2/1.jpg"]
            .map(|path| image(input, PathBuf::from(path), false));

        let recorder = Recorder::new();
        let fs = empty();
        let mut unreadable = Unreadable::new(&fs);

        let books = directory_books(
            &recorder,
            images.into(),
            |path| {
                if path.ends_with("1/2.jpg") {
                    return Err(io::Error::from(io::ErrorKind::PermissionDenied));
                }

                Ok((path.to_owned(), 1))
            },
            unresolved,
            &mut unreadable,
        );

        let described = recorder.end();
        let labels = books.values().map(|b| &b.label[..]).collect::<Vec<_>>();
        assert_eq!(labels, ["2"]);
        assert_eq!(unreadable.places.len(), 1);

        let diagnostics = described.diagnostics();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].severity(), Severity::Error);
        assert_eq!(diagnostics[0].file(), Some("n/1/2.jpg"));
    }

    #[cfg(unix)]
    #[test]
    fn names_which_are_not_utf8_are_warned_about() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let input = Path::new("n");
        let path = |bytes: &[u8]| PathBuf::from(OsStr::from_bytes(bytes));

        let images = vec![
            image(input, path(b"n/1/1.jpg"), false),
            image(input, path(b"n/1/\xff.jpg"), false),
            image(input, path(b"n/2 \xff/1.jpg"), false),
            image(input, path(b"n/2 \xff/2.jpg"), false),
        ];

        let recorder = Recorder::new();
        let books = directory_books(
            &recorder,
            images,
            |path| Ok((path.to_owned(), 1)),
            unresolved,
            &mut Unreadable::new(&empty()),
        );
        let described = recorder.end();
        assert_eq!(books.len(), 1);

        let diagnostics = described.diagnostics();
        let files = diagnostics.iter().map(|d| d.file()).collect::<Vec<_>>();
        assert_eq!(files, [Some("n/1/\u{fffd}.jpg"), Some("n/2 \u{fffd}")]);
        assert!(
            diagnostics
                .iter()
                .all(|d| d.severity() == Severity::Warning)
        );
    }

    #[test]
    fn outcomes_count_what_went_wrong() {
        let message = |failed, unreadable| outcome(failed, unreadable).map_err(|e| e.to_string());

        assert_eq!(message(0, 0), Ok(()));
        assert_eq!(message(1, 0), Err("1 volume failed".to_owned()));
        assert_eq!(
            message(2, 1),
            Err("2 volumes failed, 1 input could not be read".to_owned())
        );
    }

    /// A filesystem with each of `files` in it.
    fn memory(files: &[&str]) -> Memory {
        let memory = Memory::new();
        put(&memory, files);
        memory
    }

    fn put(memory: &Memory, files: &[&str]) {
        for file in files {
            memory.put(file, b"contents").unwrap();
        }
    }

    /// The names of what is in `path`.
    fn list(memory: &Memory, path: &str) -> Vec<String> {
        let mut names = memory
            .read_dir(path)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    /// Runs on `/in` without the picker, returning the error, the diagnostics
    /// and the files written to `/out`.
    fn run(memory: &Memory) -> (Option<String>, Vec<(Severity, String)>, Vec<String>) {
        memory.create_dir_all("/out").unwrap();

        let opts = opts(&["-n", "--name=X", "--out", "/out", "/in"]);
        let fs = Filesystem::from(memory.clone());
        let recorder = Recorder::new();
        let error = entry(&recorder, &fs, &opts).err().map(|e| e.to_string());

        let diagnostics = recorder
            .end()
            .diagnostics()
            .iter()
            .map(|d| {
                let file = Path::new(d.file().unwrap_or_default());
                let file = file.strip_prefix("/in").unwrap_or(file);
                (d.severity(), file.display().to_string())
            })
            .collect();

        (error, diagnostics, list(memory, "/out"))
    }

    #[test]
    fn broken_archive_fails_after_the_rest_is_written() {
        let memory = memory(&["/in/Vol 1/1.jpg", "/in/Vol 2.zip", "/in/Vol 3/1.jpg"]);

        let (error, _, written) = run(&memory);
        assert_eq!(error.as_deref(), Some("1 input could not be read"));
        assert_eq!(written, ["X 001.cbz", "X 003.cbz"]);
    }

    #[test]
    fn unreadable_directory_fails_after_the_rest_is_written() {
        let memory = memory(&["/in/Vol 1/1.jpg", "/in/Vol 2/1.jpg"]);

        // Permissions are not enforced in memory. The input and the first
        // volume are read before this.
        _ = memory.fail_reads(2, 1, ErrorKind::PermissionDenied);

        let (error, diagnostics, written) = run(&memory);
        assert_eq!(error.as_deref(), Some("1 input could not be read"));
        assert_eq!(diagnostics, [(Severity::Error, "Vol 2".to_owned())]);
        assert_eq!(written, ["X 001.cbz"]);
    }

    #[test]
    fn symlinks_are_followed_for_files() {
        let memory = memory(&["/elsewhere/1.jpg"]);
        memory.create_dir_all("/in/Vol 1").unwrap();
        memory
            .symlink("/elsewhere/1.jpg", "/in/Vol 1/1.jpg")
            .unwrap();
        memory.symlink("/elsewhere", "/in/Vol 2").unwrap();

        let (error, diagnostics, written) = run(&memory);
        assert_eq!(error, None);
        assert_eq!(diagnostics, [(Severity::Warning, "Vol 2".to_owned())]);
        assert_eq!(written, ["X 001.cbz"]);

        // An incomplete volume is not written.
        put(&memory, &["/in/Vol 3/1.jpg"]);
        memory.symlink("missing.jpg", "/in/Vol 3/2.jpg").unwrap();
        memory.symlink("missing.txt", "/in/Vol 3/2.txt").unwrap();

        let (error, _, written) = run(&memory);
        assert_eq!(error.as_deref(), Some("1 input could not be read"));
        assert_eq!(written, ["X 001.cbz"]);
    }

    #[test]
    fn failed_write_leaves_no_part_file_and_keeps_the_existing_book() {
        let opts = opts(&["-n", "--name=X", "--force", "--out=/out", "/in"]);

        // Runs with one change failing once `after` others are made, returning
        // the error of the volume if that is reached.
        let fail = |after| {
            let memory = memory(&["/in/Vol 1/1.jpg"]);
            memory.put("/out/X 001.cbz", b"existing").unwrap();
            _ = memory.fail(after, 1);

            let fs = Filesystem::from(memory.clone());
            let recorder = Recorder::new();
            let result = entry(&recorder, &fs, &opts);
            let described = recorder.end();

            if !memory.fail(0, 0) {
                assert!(result.is_ok());
                assert_ne!(memory.read("/out/X 001.cbz").unwrap(), b"existing");
                return None;
            }

            assert_eq!(result.unwrap_err().to_string(), "1 volume failed");
            assert_eq!(list(&memory, "/out"), ["X 001.cbz"]);
            assert_eq!(memory.read("/out/X 001.cbz").unwrap(), b"existing");

            let task = described.group("writing").task("X 001.cbz");
            Some(task.error().unwrap().to_owned())
        };

        // Every change a book takes, from the first to the last one. Change 0
        // makes the output directory, which is there, so it can't fail a book.
        let errors = (1..).map_while(fail).collect::<Vec<_>>();

        let created = &errors[0];
        assert!(created.starts_with("Failed to create file"), "{created}");

        let written = &errors[1];
        assert!(written.starts_with("Failed to write file"), "{written}");

        let renamed = errors.last().unwrap();
        assert!(renamed.starts_with("Failed to rename"), "{renamed}");
    }

    #[test]
    fn the_current_directory_is_the_default() {
        assert_eq!(opts(&[]).path, [Path::new(".")]);
        assert_eq!(opts(&["a", "b"]).path, [Path::new("a"), Path::new("b")]);
    }

    /// Runs on `paths` without the picker, returning the notes.
    fn run_noted(
        memory: &Memory,
        out: &str,
        name: &str,
        args: &[&str],
        paths: &[&str],
    ) -> Vec<String> {
        let mut opts = opts(&["-n", "--name", name]);
        let parsed = self::opts(args);
        opts.force = parsed.force;
        opts.volume_digits = parsed.volume_digits;
        opts.out = Some(PathBuf::from(out));
        opts.path = paths.iter().map(PathBuf::from).collect();

        let recorder = Recorder::new();
        entry(&recorder, &Filesystem::from(memory.clone()), &opts).unwrap();
        let described = recorder.end();
        described.notes().into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn output_in_the_input_can_be_written_again() {
        // The numbers in the last name are what its archives are numbered by.
        for name in ["X", "X v3"] {
            for args in [&[][..], &["--force"], &["--volume-digits=1"]] {
                let memory = memory(&["/in/Vol 1/1.jpg", "/in/Vol 2/1.jpg", "/in/Vol 3/1.jpg"]);

                assert!(run_noted(&memory, "/in", name, args, &["/in"]).is_empty());
                let files = list(&memory, "/in");
                assert_eq!(files.len(), 6, "{files:?}");

                for _ in 0..2 {
                    let notes = run_noted(&memory, "/in", name, args, &["/in"]);
                    assert_eq!(notes.len(), 1, "{notes:?}");
                    assert!(notes[0].starts_with("Left out 3 archives"), "{notes:?}");
                    assert_eq!(list(&memory, "/in"), files);
                }
            }
        }
    }

    #[test]
    fn output_without_another_source_is_done() {
        let memory = memory(&["/in/Vol 1/1.jpg", "/in/Vol 2/1.jpg"]);
        run_noted(&memory, "/in", "X", &[], &["/in"]);
        memory.remove_dir_all("/in/Vol 1").unwrap();

        let modified = || memory.metadata("/in/X 001.cbz").unwrap().modified();
        let before = modified().unwrap();

        for args in [&[][..], &["--force"]] {
            let mut opts = opts(&["-n", "--name=X", "--out=/in", "/in"]);
            opts.force = !args.is_empty();

            let recorder = Recorder::new();
            entry(&recorder, &Filesystem::from(memory.clone()), &opts).unwrap();
            let described = recorder.end();

            let task = described.group("writing").task("X 001.cbz");
            assert_eq!(
                task.outcome(),
                Outcome::Skipped("already done, it is its own source")
            );
            assert_eq!(modified().unwrap(), before);
            assert_eq!(list(&memory, "/in"), ["Vol 2", "X 001.cbz", "X 002.cbz"]);
        }
    }

    #[test]
    fn output_is_never_read_while_it_is_replaced() {
        let memory = memory(&["/in/Vol 1/1.jpg", "/in/Vol 2/1.jpg"]);
        run_noted(&memory, "/in", "X", &[], &["/in"]);
        let fs = Filesystem::from(memory);

        // As if the name was given in the picker.
        let archive = || {
            let mut book = book("", "X 001.cbz", 1);
            book.source.path = PathBuf::from("/in/X 001.cbz");
            book.source.kind = BookSourceType::Archive(Archive::Zip);
            book.pages[0].path = RelativePathBuf::from("p0.jpg");
            book
        };

        let volume = |number, book| Volume {
            number,
            books: vec![Rc::new(book)],
            picked: Some(0),
        };

        let vol_1 = || book("/in", "Vol 1", 0);

        for (first, second, failed) in [(archive(), archive(), 0), (vol_1(), archive(), 1)] {
            let mut state = State::default();
            state.volumes.push(volume(1, first));
            state.volumes.push(volume(3, second));

            let opts = opts(&["--force", "--dry-run", "--out=/in"]);

            let recorder = Recorder::new();
            let count = write_volumes(&recorder, &fs, &opts, &state, "X");
            let described = recorder.end();
            assert_eq!(count.unwrap(), failed);

            if failed > 0 {
                let task = described.group("writing (dry run)").task("X 003.cbz");
                assert!(task.error().unwrap().starts_with("Refusing to read"));
            }
        }
    }

    #[test]
    fn output_below_the_input_is_left_out() {
        let memory = memory(&["/in/Vol 1/1.jpg"]);
        assert!(run_noted(&memory, "/in/out", "X", &[], &["/in"]).is_empty());

        for args in [&[][..], &["--force"]] {
            // Another name, which its archives can't be told by.
            for name in ["X", "Y"] {
                let paths = ["/in", "/in/../in"];
                let notes = run_noted(&memory, "/in/../in/out", name, args, &paths);
                assert_eq!(notes.len(), 1, "{notes:?}");
                assert!(notes[0].contains("the output directory"), "{notes:?}");
            }
        }

        assert_eq!(list(&memory, "/in/out"), ["X 001.cbz", "Y 001.cbz"]);
    }

    #[test]
    fn current_directory_is_only_left_out_if_given_as_output() {
        let memory = Memory::new();
        memory.create_dir_all("/in/current").unwrap();
        memory.set_current_dir("/in/current").unwrap();
        let fs = Filesystem::from(memory);
        let paths = [PathBuf::from("..")];

        for (args, left_out) in [(&[][..], 0), (&["--out", "."], 1)] {
            let opts = opts(args);
            assert_eq!(opts.out_dir(), Path::new("."));

            let recorder = Recorder::new();
            let mut unreadable = Unreadable::new(&fs);
            super::scan(&recorder, &fs, &paths, opts.out.as_deref(), &mut unreadable);
            let described = recorder.end();

            let notes = described.notes();
            assert_eq!(notes.len(), left_out, "{notes:?}");
        }
    }

    #[test]
    fn output_given_as_a_path_is_searched() {
        for given in ["/in/out", "/in/out/Vol 2"] {
            let memory = memory(&["/in/Vol 1/1.jpg", "/in/out/Vol 2/1.jpg"]);

            assert!(run_noted(&memory, "/in/out", "X", &[], &["/in", given]).is_empty());
            let files = list(&memory, "/in/out");
            assert_eq!(files, ["Vol 2", "X 001.cbz", "X 002.cbz"]);
        }
    }
}
