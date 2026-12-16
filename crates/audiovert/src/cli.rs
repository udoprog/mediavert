use core::cell::Cell;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use clap::Parser;
use relative_path::RelativePath;
use termcolor::{ColorChoice, StandardStream};

use crate::bitrates::Bitrates;
use crate::condition::{Condition, FromCondition, ToCondition};
use crate::config::{ArchiveId, Config, Db, Source};
use crate::error::{Context, Error, Message, Result};
use crate::format::Format;
use crate::link::MaybeLink;
use crate::out::{Colors, Out, blank, error, info, warn};
use crate::set_bit_rate::SetBitRate;
use crate::shell::{self, FormatCommand};
use crate::tasks::{
    Exists, MatchingConversion, TaskKind, Tasks, TransferKind, Trash, TrashWhat, Unsupported,
};

const PART: &str = "part";

/// A tool to perform batch conversion of audio.
#[derive(Parser)]
pub struct Audiovert {
    /// If set, forces overwriting of existing files if a source file exists and
    /// the destination file also exists.
    #[arg(short = 'f', long)]
    force: bool,
    /// If set, enables verbose output.
    #[arg(short = 'v', long)]
    verbose: bool,
    /// Directory that source files are moved to by `--trash-source`. Existing
    /// files in it are never overwritten, a clash gives `name (1).ext`
    /// [default: ~/trash, or ~/Trash if that exists].
    #[arg(long)]
    trash: Option<PathBuf>,
    /// If set, a source file is moved to the trash once all of the tasks
    /// reading it have succeeded. Directories below a searched path which this
    /// leaves empty are removed. Files inside of archives and files moved with
    /// `--move` are not trashed. A destination which already exists counts as
    /// success.
    #[arg(short = 'r', long)]
    trash_source: bool,
    /// Conversion pairs to perform, like flac=mp3 which would mean converting
    /// from flac to mp3. This also takes special values like lossless=<format>,
    /// lossy=<format>.
    ///
    /// The target <format> can also specify an exact format or the special
    /// keyword same. A bare <format> converts every file to that format, and a
    /// bare same keeps every file as it is. With this, flexible rules of
    /// conversions can be defined.
    ///
    /// By default, conversions are performed from lossless formats to mp3, and
    /// to link lossy formats.
    ///
    /// Note that multiple matching conversions can be specified, in which case
    /// multiple target files will be produced.
    #[arg(short = 'c', long)]
    conversion: Vec<Condition>,
    /// If set, performs a dry run without making any changes. This also implies
    /// verbose.
    #[arg(short = 'D', long)]
    dry_run: bool,
    /// If set, continues processing files even if errors are encountered.
    #[arg(short = 'k', long)]
    keep_going: bool,
    /// Output base directory for converted files.
    #[arg(short = 'o', long)]
    to: Option<PathBuf>,
    /// If set, uses metadata to determine the output path. Without `--to` the
    /// path is built inside of the searched directory. A file missing any of
    /// the year, album, artist, title or track number tags is reported as an
    /// error and skipped, or runs anyway with `--keep-going`.
    ///
    /// The output path will be:
    ///
    /// {Artist}/{Album} ({Year})/[{Media} {Disc:02}/]{Artist} - {Album} - {Track:02} - {Title}.{ext}
    ///
    /// The disc directory is only used when the disc total is greater than
    /// one.
    #[arg(long)]
    meta: bool,
    /// If set, dumps metadata for each file processed with `--meta`.
    #[arg(long)]
    meta_dump: bool,
    /// If set, uses internal metadata writer based on lofty instead of ffmpeg.
    #[arg(long)]
    meta_internal: bool,
    /// If set, dumps metadata for each file processed with `--meta` that has
    /// errors.
    #[arg(long)]
    meta_dump_error: bool,
    /// If set, moves files instead of creating hard links when transferring.
    /// Files from archives are always copied.
    #[arg(long)]
    r#move: bool,
    /// Bitrates to use when performing conversions. This has the format
    /// <format>=<number> where <number> is the desired bitrate in kbps. If 0 is
    /// set, then the default bitrate for that format is used.
    ///
    /// Default bitrates are 320kbps for mp3 and 192kbps for ogg and aac.
    #[arg(long)]
    bitrates: Vec<SetBitRate>,
    /// If set, forces re-encoding of the formats specified in --bitrates.
    #[arg(long)]
    force_bitrates: bool,
    /// Path to ffmpeg binary to use when performing conversions.
    #[arg(long, default_value = "ffmpeg")]
    ffmpeg_bin: PathBuf,
    /// The extension to use for partial conversion files.
    ///
    /// These are used in place of the target file during conversion, and
    /// renamed once conversion has been verified to be successful.
    ///
    /// If these files are encountered during future conversions, they will be
    /// removed.
    #[arg(long, default_value = PART)]
    part_ext: String,
    /// Paths to process.
    paths: Vec<PathBuf>,
}

/// Entry for `audiovert`.
///
/// See [`crate`] documentation.
pub fn entry(opts: &Audiovert) -> Result<()> {
    // Current indentation level for output.
    let indent = Cell::new(0);

    // Collection of bitrates.
    let mut bitrates = Bitrates::default();

    // Formats to re-encode.
    let mut forced_bitrates = HashSet::new();

    for bitrate in &opts.bitrates {
        let mut matched = false;

        for (format, to) in bitrate.from.pick_bitrates(&mut bitrates) {
            let Some(default_bitrate) = format.default_bitrate() else {
                continue;
            };

            matched = true;

            if opts.force_bitrates {
                forced_bitrates.insert(format);
            }

            *to = if bitrate.bitrate == 0 {
                default_bitrate
            } else {
                bitrate.bitrate
            };
        }

        if !matched {
            return Err(Error::from(Message::CustomBitrate(
                bitrate.from.to_string(),
            )));
        }
    }

    let trash = match &opts.trash {
        Some(p) => p.clone(),
        None => 'trash: {
            let mut trash = env::home_dir().context(Message::MissingHomeDir)?;

            for d in ["trash", "Trash"] {
                trash.push(d);

                if trash.is_dir() {
                    break 'trash trash;
                }

                trash.pop();
            }

            trash.push("trash");
            trash
        }
    };

    let mut config = Config {
        bitrates,
        conversion: opts.conversion.clone(),
        dry_run: opts.dry_run,
        ffmpeg: opts.ffmpeg_bin.clone(),
        force: opts.force,
        forced_bitrates,
        keep_going: opts.keep_going,
        meta_dump_error: opts.meta_dump_error,
        meta_dump: opts.meta_dump,
        meta_internal: opts.meta_internal,
        meta: opts.meta,
        part_ext: opts.part_ext.clone(),
        paths: opts.paths.clone(),
        r#move: opts.r#move,
        to_dir: opts.to.clone(),
        trash_source: opts.trash_source,
        trash,
        verbose: opts.verbose || opts.dry_run,
    };

    if config.paths.is_empty() {
        config.paths.push(PathBuf::from("."));
    }

    if config.conversion.is_empty() {
        config.conversion.push(Condition::FromTo {
            from: FromCondition::Lossless,
            to: ToCondition::Exact(Format::Mp3),
        });

        config.conversion.push(Condition::FromTo {
            from: FromCondition::Lossy,
            to: ToCondition::Same,
        });
    }

    let cols = Colors::new();

    let o = StandardStream::stdout(ColorChoice::Auto);
    let mut o = o.lock();
    let mut o = Out::new(&indent, &cols, &mut o);
    run(&mut o, &config)
}

fn run(o: &mut Out<'_>, config: &Config) -> Result<()> {
    let mut tasks = Tasks::new();
    config.populate(&mut tasks)?;

    for Unsupported { source, ext } in tasks.unsupported.drain(..) {
        warn!(o, "Unsupported extension: {ext}");
        let mut o = o.indent(1);
        tasks.db.dump(&mut o, &source)?;
    }

    if config.verbose {
        for Exists { source, path } in tasks.already_exists.drain(..) {
            warn!(o, "already exists (--force to remove):");
            let mut o = o.indent(1);
            tasks.db.dump(&mut o, &source)?;
            o.link("to", &path)?;
        }
    }

    for e in &tasks.errors {
        error!(o, "Error:");
        let mut o = o.indent(1);
        tasks.db.dump(&mut o, &e.source)?;

        for m in &e.messages {
            error!(o, "{m}");
        }

        if config.meta_dump_error
            && let Some(m) = tasks.meta.get(&e.source)
        {
            let mut o = o.indent(1);
            m.dump(&mut o)?;
        }
    }

    if config.meta_dump {
        for task in &tasks.tasks {
            tasks.db.dump(o, &task.source)?;

            if let Some(m) = tasks.meta.get(&task.source) {
                info!(o, "Meta:");
                let mut o = o.indent(1);
                m.dump(&mut o)?;
            } else {
                info!(o, "Meta: <none>");
            }
        }
    }

    if !tasks.errors.is_empty() && !config.keep_going {
        return Err(Error::from(Message::AbortingDueToErrors));
    }

    if config.verbose {
        for MatchingConversion {
            source,
            from,
            to_formats,
        } in tasks.matching_conversions.drain(..)
        {
            let to_formats = to_formats
                .iter()
                .map(|f| f.to_string())
                .collect::<Vec<_>>()
                .join(", ");

            info!(o, "Found matching conversions: {from} -> {to_formats}");
            let mut o = o.indent(1);
            tasks.db.dump(&mut o, &source)?;
        }
    }

    let total = tasks.tasks.len();
    let mut failed = HashSet::new();

    for c in &mut tasks.tasks {
        if c.is_completed() {
            continue;
        }

        info!(
            o,
            "Task #{}/#{total}: {}",
            c.index.saturating_add(1),
            c.kind
        );
        let mut o = o.indent(1);

        tasks.db.dump(&mut o, &c.source)?;
        o.link("to", &c.to_path)?;

        for (reason, path) in c.pre_remove.drain(..) {
            info!(o, "removing {reason}");
            let mut o = o.indent(1);

            if config.verbose {
                blank!(o, "rm {}", shell::path(&path));
            } else {
                blank!(o, "rm <to>.{}", config.part_ext);
            }

            if !config.dry_run
                && let Err(e) = fs::remove_file(&path)
            {
                error!(o, "{e}");
                failed.insert(c.index);
            }
        }

        match c.kind {
            TaskKind::Convert {
                ref part_path,
                to,
                ref mut converted,
                ref mut tagged,
                ..
            } => {
                if !*converted {
                    let (argument, archive) = match &c.source {
                        Source::File { file } => {
                            let file = tasks.db.file(*file)?;
                            (file.as_os_str(), None)
                        }
                        Source::Archive { archive, path } => {
                            (OsStr::new("pipe:"), Some((*archive, path)))
                        }
                    };

                    let mut command = Command::new(&config.ffmpeg);
                    command.args(["-hide_banner", "-loglevel", "error"]);

                    // Keeps ffmpeg off the terminal; archive sources are piped through stdin.
                    if archive.is_none() {
                        command.arg("-nostdin");
                    }

                    command.args([OsStr::new("-i"), argument]);

                    if !config.meta_internal {
                        command.args(["-map_metadata", "0"]);
                    }

                    to.bitrate(config, &mut command);
                    command.args(["-f", to.ffmpeg_format()]);
                    command.arg(part_path);

                    let mut f = FormatCommand::new(&command);

                    if !config.verbose {
                        f.replace(config.ffmpeg.as_os_str(), "<ffmpeg>");

                        if archive.is_none() {
                            f.replace(argument, "<from>");
                        }

                        f.replace(part_path.as_os_str(), format!("<to>.{}", config.part_ext));
                    }

                    if !config.make_dir(&mut o, "partial", part_path)? {
                        continue;
                    }

                    {
                        blank!(o, "{f}");
                        let mut o = o.indent(1);

                        if !config.dry_run {
                            let status = if let Some((archive, path)) = archive {
                                command.stdin(Stdio::piped());
                                write_source_to_stdin(&mut command, &tasks.db, archive, path)
                                    .map_err(|e| format!("{e:#}"))
                            } else {
                                command
                                    .status()
                                    .map_err(|e| format!("{}: {e}", shell::path(&config.ffmpeg)))
                            };

                            let status = match status {
                                Ok(status) => status,
                                Err(e) => {
                                    error!(o, "{e}");
                                    discard_part(&mut o, config, part_path)?;
                                    continue;
                                }
                            };

                            *converted = status.success();

                            if !*converted {
                                error!(o, "ffmpeg failed: {status}");
                                let mut o = o.indent(1);
                                tasks.db.dump(&mut o, &c.source)?;
                                discard_part(&mut o, config, part_path)?;
                                continue;
                            }
                        } else {
                            *converted = true;
                        }

                        if !config.meta_internal {
                            *tagged = true;
                        }
                    }

                    if !*tagged {
                        if let Some(meta) = tasks.meta.get(&c.source) {
                            blank!(o, "tag <to>.{} ({} tags)", config.part_ext, meta.len());

                            if !config.dry_run {
                                if let Err(e) = meta.tag_file(to, part_path) {
                                    error!(o, "{e:#}");
                                    discard_part(&mut o, config, part_path)?;
                                } else {
                                    *tagged = true;
                                }
                            } else {
                                *tagged = true;
                            }
                        } else {
                            blank!(o, "tag <to>.{} (no tags)", config.part_ext);
                            *tagged = true;
                        }
                    }

                    if *converted && *tagged && !c.moved {
                        if !config.make_dir(&mut o, "rename", &c.to_path)? {
                            continue;
                        }

                        blank!(o, "mv <to>.{} <to>", config.part_ext);
                        let mut o = o.indent(1);

                        if config.verbose {
                            o.link("from", part_path)?;
                            o.link("to", &c.to_path)?;
                        }

                        if !config.dry_run {
                            if let Err(e) = fs::rename(part_path, &c.to_path) {
                                error!(o, "{e}");
                                discard_part(&mut o, config, part_path)?;
                            } else {
                                c.moved = true;
                            }
                        } else {
                            c.moved = true;
                        }
                    }
                }
            }
            TaskKind::Transfer { kind } => {
                if !c.moved {
                    if !config.make_dir(&mut o, kind, &c.to_path)? {
                        continue;
                    }

                    if config.verbose {
                        tasks.db.dump(&mut o, &c.source)?;
                        o.link("to", &c.to_path)?;
                    } else {
                        blank!(o, "{} <from> <to>", kind.symbolic_command());
                    }

                    if !config.dry_run {
                        let result = tasks.db.move_to(&c.source, &c.to_path, kind);

                        if let Err(e) = result {
                            error!(o, "{e:#}");
                        } else {
                            c.moved = true;
                        }
                    } else {
                        c.moved = true;
                    }
                }
            }
        }
    }

    failed.extend(
        tasks
            .tasks
            .iter()
            .filter(|c| !c.is_completed())
            .map(|c| c.index),
    );

    let mut n = 0u32;

    // A source is trashed once, and only if every task reading it completed.
    // Trashing is meaningless for a source that was moved away.
    let mut sources = Vec::new();
    let mut trashable = HashMap::new();

    if config.trash_source {
        for c in &tasks.tasks {
            let Source::File { file } = c.source else {
                continue;
            };

            let ok = c.is_completed()
                && !matches!(
                    c.kind,
                    TaskKind::Transfer {
                        kind: TransferKind::Move
                    }
                );

            trashable
                .entry(file)
                .and_modify(|e: &mut bool| *e &= ok)
                .or_insert_with(|| {
                    sources.push(file);
                    ok
                });
        }
    }

    for file in sources {
        if !trashable[&file] || tasks.keep_files.contains(&file) {
            continue;
        }

        let path = tasks.db.file(file)?;

        let new;

        let file_name = match path.file_name() {
            Some(name) => name,
            None => {
                new = OsString::from(format!("file{}", n));
                n += 1;
                &new
            }
        };

        tasks.to_trash.push(Trash {
            what: TrashWhat::SourceFile,
            path: path.clone(),
            name: file_name.to_owned(),
        });
    }

    // Ensure trash directory exists.
    if !tasks.to_trash.is_empty() && !config.trash.is_dir() {
        info!(o, "Creating trash directory");

        let mut o = o.indent(1);

        blank!(o, "path: {}", shell::path(&config.trash));

        if !config.dry_run
            && let Err(e) = fs::create_dir_all(&config.trash)
        {
            error!(o, "{e}");
        }
    }

    let trash_total = tasks.to_trash.len();
    let mut trash_failed = 0usize;
    let mut trashed = HashSet::new();
    let mut taken = HashSet::new();

    // Move files to trash.
    for Trash { what, path, name } in tasks.to_trash.drain(..) {
        let mut index = 0;
        let mut trash_path = free_trash_path(&config.trash, &name, &mut index, &taken);

        info!(o, "Trashing {what}");
        let mut o = o.indent(1);
        o.link("from", &path)?;

        let result = if config.dry_run {
            Ok(())
        } else {
            move_to_trash(
                &path,
                &config.trash,
                &name,
                &mut index,
                &taken,
                &mut trash_path,
            )
        };

        o.link("to", &MaybeLink::new(trash_path.clone()))?;
        taken.insert(trash_path);

        match result {
            Ok(()) => {
                trashed.insert(path.to_path_buf());
            }
            Err(e) => {
                error!(o, "{e:#}");
                trash_failed += 1;
            }
        }
    }

    remove_empty_dirs(o, config, trashed)?;

    let mut failures = Vec::new();

    if !failed.is_empty() {
        failures.push(format!("{} of {total} tasks failed", failed.len()));
    }

    if trash_failed > 0 {
        failures.push(format!(
            "{trash_failed} of {trash_total} files could not be trashed"
        ));
    }

    if !failures.is_empty() {
        return Err(Error::from(Message::Failures(failures.join(", "))));
    }

    Ok(())
}

/// Moves `from` into the trash without ever replacing an existing file, by
/// hard-linking it to the first free name and then removing the source.
/// Removes the partial file of a failed conversion, reporting if that fails.
fn discard_part(o: &mut Out<'_>, config: &Config, part_path: &Path) -> Result<()> {
    if config.dry_run {
        return Ok(());
    }

    if let Err(e) = fs::remove_file(part_path)
        && e.kind() != io::ErrorKind::NotFound
    {
        error!(o, "removing {}: {e}", shell::path(part_path));
    }

    Ok(())
}

fn move_to_trash(
    from: &Path,
    trash: &Path,
    name: &OsStr,
    index: &mut u32,
    taken: &HashSet<PathBuf>,
    to: &mut PathBuf,
) -> Result<()> {
    loop {
        match fs::hard_link(from, &*to) {
            Ok(()) => break,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                *to = free_trash_path(trash, name, index, taken);
            }
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
                return Err(e).context(Message::TrashCrossesDevices);
            }
            Err(e) => return Err(e).context(Message::TrashLink),
        }
    }

    if let Err(e) = fs::remove_file(from) {
        let _ = fs::remove_file(&*to);
        return Err(e).context(Message::TrashRemoveSource);
    }

    Ok(())
}

/// Returns the first `name`, `stem (N).ext`, ... in `trash` starting from
/// `index` which neither exists nor is taken by an earlier entry this run.
fn free_trash_path(
    trash: &Path,
    name: &OsStr,
    index: &mut u32,
    taken: &HashSet<PathBuf>,
) -> PathBuf {
    let name = Path::new(name);

    loop {
        let candidate = if *index == 0 {
            trash.join(name)
        } else {
            let mut file_name = name.file_stem().unwrap_or(name.as_os_str()).to_owned();
            file_name.push(format!(" ({index})"));

            if let Some(ext) = name.extension() {
                file_name.push(".");
                file_name.push(ext);
            }

            trash.join(file_name)
        };

        *index += 1;

        if !taken.contains(&candidate) && fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
}

/// Removes directories left empty by trashing `gone`, deepest first. Only
/// directories strictly below the searched path a file was found under are
/// considered, so searched paths and anything above them are never removed.
///
/// In a dry run `gone` still exists on disk, so a directory counts as empty
/// when everything in it is planned to go.
fn remove_empty_dirs(o: &mut Out<'_>, config: &Config, mut gone: HashSet<PathBuf>) -> Result<()> {
    let roots = config
        .paths
        .iter()
        .filter(|p| p.is_dir())
        .collect::<Vec<_>>();

    // Keyed by depth so that children are visited before their parents.
    let mut candidates = BTreeMap::<usize, HashSet<PathBuf>>::new();

    for file in &gone {
        // The deepest searched path containing the file, so that a path
        // argument nested in another one is never removed.
        let Some(root) = roots
            .iter()
            .filter(|root| file.starts_with(root))
            .max_by_key(|root| root.components().count())
        else {
            continue;
        };

        let mut dir = file.as_path();

        while let Some(parent) = dir.parent() {
            dir = parent;

            if !dir.starts_with(root) || dir.components().count() <= root.components().count() {
                break;
            }

            candidates
                .entry(dir.components().count())
                .or_default()
                .insert(dir.to_path_buf());
        }
    }

    for (_, dirs) in candidates.into_iter().rev() {
        for dir in dirs {
            if roots.iter().any(|root| dir == **root) || !is_empty_dir(&dir, &gone) {
                continue;
            }

            info!(o, "Removing empty directory");
            let mut o = o.indent(1);
            blank!(o, "path: {}", shell::path(&dir));

            if !config.dry_run
                && let Err(e) = fs::remove_dir(&dir)
            {
                error!(o, "{e}");
                continue;
            }

            gone.insert(dir);
        }
    }

    Ok(())
}

/// Tests if `path` is a directory with nothing in it other than `gone`.
fn is_empty_dir(path: &Path, gone: &HashSet<PathBuf>) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };

    for e in entries {
        let Ok(e) = e else {
            return false;
        };

        if !gone.contains(&e.path()) {
            return false;
        }
    }

    true
}

fn write_source_to_stdin(
    command: &mut Command,
    archives: &Db,
    archive: ArchiveId,
    path: &RelativePath,
) -> Result<ExitStatus> {
    let contents = archives
        .archive_contents(archive, path)
        .context(Message::ReadingSourceContents)?;
    let mut child = command.spawn().context(Message::SpawningProcess)?;

    let written = match child.stdin.take() {
        Some(mut stdin) => stdin
            .write_all(&contents)
            .and_then(|()| stdin.flush())
            .context(Message::WritingStdin),
        None => Err(Error::from(Message::MissingStdin)),
    };

    let status = child.wait().context(Message::WaitingForProcess)?;

    // A process which exits early breaks the pipe, its status says why.
    if status.success() {
        written?;
    }

    Ok(status)
}
