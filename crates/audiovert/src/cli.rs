use core::fmt::{self, Write as _};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::thread;

use clap::Parser;
use fanfare::{Data, Diagnostic, Exit, List, Scope, Text};
use terrarium::Filesystem;

use crate::bitrates::Bitrates;
use crate::condition::{Condition, FromCondition, ToCondition};
use crate::config::{Config, Db, FileOps, Source, is_link_unsupported, replace};
use crate::error::{Context, Error, Message, Result};
use crate::format::Format;
use crate::meta::{self, Meta};
use crate::set_bit_rate::SetBitRate;
use crate::shell::{self, FormatCommand};
use crate::tasks::{Exists, Task, TaskKind, Tasks, TransferKind, Trash, Unreadable, Unsupported};

const PART: &str = "part";

/// A tool to perform batch conversion of audio.
#[derive(Parser)]
pub struct Audiovert {
    /// If set, forces overwriting of existing files if a source file exists and
    /// the destination file also exists.
    #[arg(short = 'f', long)]
    force: bool,
    /// Directory that source files are moved to by `--trash-source`. Existing
    /// files in it are never overwritten, a clash gives `name (1).ext`. It is
    /// not searched for sources, as with `--to`, even without `--trash-source`
    /// [default: ~/trash, or ~/Trash if that exists].
    #[arg(long)]
    trash: Option<PathBuf>,
    /// If set, a source file is moved to the trash once all of the tasks
    /// reading it have succeeded. Directories below a searched path which this
    /// leaves empty are removed. Files inside of archives and files moved with
    /// `--move` are not trashed, nor are files which are their own destination.
    /// A destination which already exists counts as success.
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
    /// `--verbose`.
    #[arg(short = 'D', long)]
    dry_run: bool,
    /// If set, continues processing files even if errors are encountered. A file
    /// or archive which cannot be read or planned is skipped, and so is a
    /// directory which cannot be read.
    #[arg(short = 'k', long)]
    keep_going: bool,
    /// Output base directory for converted files. If it is below a searched path
    /// it is left out, unless it or a directory inside of it is itself given as
    /// a path.
    #[arg(short = 'o', long)]
    to: Option<PathBuf>,
    /// If set, uses metadata to determine the output path. Without `--to` the
    /// path is built inside of the searched directory. A file missing any of
    /// the year, album, artist, title or track number tags is reported as an
    /// error, which aborts the run, or is skipped with `--keep-going`.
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
    /// If set, moves files instead of creating hard links when transferring. Of
    /// a symlink only the link itself is removed, not the file it points at.
    /// Files from archives are always copied. A file which is also converted is
    /// moved after that, and stays where it is if that fails.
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
    /// The extension to use for partial files.
    ///
    /// These are used in place of the target file while it is converted, linked
    /// or copied, and renamed once that has been verified to be successful.
    ///
    /// If these files are encountered during future runs, they will be removed.
    #[arg(long, default_value = PART, value_parser = parse_part_ext)]
    part_ext: String,
    /// Paths to process.
    paths: Vec<PathBuf>,
}

impl Audiovert {
    /// Tests if this is a dry run, which is to be shown as with `--verbose`.
    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }
}

fn parse_part_ext(ext: &str) -> Result<String, &'static str> {
    if ext.is_empty() {
        return Err("must not be empty");
    }

    if ext.contains(['/', '\\']) {
        return Err("must not contain a path separator");
    }

    Ok(ext.to_owned())
}

/// Entry for `audiovert`, reporting what it does to `scope`.
///
/// See [`crate`] documentation.
pub fn entry(scope: &Scope, fs: &Filesystem, opts: &Audiovert) -> Result<()> {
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

                if fs.is_dir(&trash) {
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
        run_command,
        ffmpeg: opts.ffmpeg_bin.clone(),
        file_ops: FileOps::default(),
        force: opts.force,
        forced_bitrates,
        fs: fs.clone(),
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

    run(scope, &config)
}

fn run(scope: &Scope, config: &Config) -> Result<()> {
    let mut tasks = Tasks::new();

    let errors = scope.step("scanning").run(|scope| {
        config.populate(scope, &mut tasks)?;
        report(scope, config, &mut tasks)
    })?;

    if errors > 0 && !config.keep_going {
        scope.hint("pass `--keep-going` to skip them and go on with the rest");
        return Err(Error::from(Message::AbortingDueToErrors(errors)));
    }

    let (failed, total) = write(scope, config, &mut tasks)?;
    let (trash_failed, trash_total) = trash(scope, config, &tasks)?;

    let mut failures = Vec::new();

    if failed > 0 {
        failures.push(format!("{failed} of {total} tasks failed"));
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

/// Reports what scanning found, and returns how many sources could not be read
/// or planned.
fn report(scope: &Scope, config: &Config, tasks: &mut Tasks) -> Result<usize> {
    for Unsupported { source, ext } in tasks.unsupported.drain(..) {
        let diagnostic = Diagnostic::warning(format_args!("Unsupported extension `{ext}`"));
        scope.emit(diagnostic.file(tasks.db.describe(&source)?));
    }

    for Unreadable { path, message } in &tasks.unreadable {
        scope.emit(Diagnostic::error(message).file(shell::path(path)));
    }

    for e in &tasks.errors {
        let mut diagnostic = Diagnostic::error(&e.message).file(tasks.db.describe(&e.source)?);

        for note in &e.notes {
            diagnostic = diagnostic.note(note);
        }

        if config.meta_dump_error
            && let Some(meta) = tasks.meta.get(&e.source)
        {
            let mut dump = String::new();
            meta.dump(&mut dump, "");
            diagnostic = diagnostic.note(dump.trim_end());
        } else if let Some(hint) = e.hint {
            diagnostic = diagnostic.hint(hint);
        }

        scope.emit(diagnostic);
    }

    if !tasks.already_exists.is_empty() {
        let mut exists = String::new();

        for Exists { source, path } in &tasks.already_exists {
            let source = tasks.db.describe(source)?;
            _ = writeln!(exists, "{} exists (from {source})", shell::path(path));
        }

        scope.output(exists);
    }

    if config.meta_dump {
        let mut dump = String::new();

        for task in &tasks.tasks {
            _ = writeln!(dump, "{}", tasks.db.describe(&task.source)?);

            match tasks.meta.get(&task.source) {
                Some(meta) => meta.dump(&mut dump, "  "),
                None => dump.push_str("  no tags\n"),
            }
        }

        scope.print(Data::new(dump));
    }

    let pending = tasks.tasks.iter().filter(|t| !t.completed).count();
    let mut result = format!("{pending} {}", plural(pending, "task"));

    match tasks.already_exists.len() {
        0 => {}
        1 => result.push_str(", 1 already exists"),
        n => _ = write!(result, ", {n} already exist"),
    }

    scope.result(result);
    Ok(tasks.errors.len().saturating_add(tasks.unreadable.len()))
}

/// Runs each task which is left to do as a task of its own, and returns how
/// many of how many failed.
fn write(scope: &Scope, config: &Config, tasks: &mut Tasks) -> Result<(usize, usize)> {
    let pending = tasks.tasks.iter().filter(|t| !t.completed).count();

    if pending == 0 {
        return Ok((0, 0));
    }

    let name = if config.dry_run {
        "writing (dry run)"
    } else {
        "writing"
    };

    let group = scope.group(name, pending);
    let mut failed = 0usize;

    for task in &mut tasks.tasks {
        if task.completed {
            continue;
        }

        if scope.interrupt().is_set() {
            return Err(Error::from(Message::Interrupted));
        }

        let file = match task.source {
            Source::File { file } => Some(file),
            Source::Archive { .. } => None,
        };

        if task.kind.is_move()
            && !task.exists
            && file.is_some_and(|file| tasks.keep_files.contains(&file))
        {
            let source = tasks.db.describe(&task.source)?;

            group
                .task(task_name(config, &task.to_path))
                .skip(format_args!(
                    "{source} is left in place, since another output made from it failed or needs it"
                ));

            continue;
        }

        let result = group
            .task(task_name(config, &task.to_path))
            .run(|scope| run_task(scope, config, &tasks.db, &tasks.meta, task));

        if result.is_ok() {
            task.completed = true;
        } else {
            failed = failed.saturating_add(1);
            tasks.keep_files.extend(file);
        }
    }

    Ok((failed, pending))
}

/// Names a task after its destination, relative to `--to` when it is in it.
fn task_name<'a>(config: &Config, to_path: &'a Path) -> impl fmt::Display + 'a {
    let path = config
        .to_dir
        .as_deref()
        .and_then(|to_dir| to_path.strip_prefix(to_dir).ok())
        .unwrap_or(to_path);

    shell::path(path)
}

fn run_task(
    scope: &Scope,
    config: &Config,
    db: &Db,
    meta: &HashMap<Source, Meta>,
    task: &Task,
) -> Result<()> {
    let source = db.describe(&task.source)?;
    scope.activity(&source);

    for (what, path) in &task.pre_remove {
        scope
            .step(format_args!("removing {what}"))
            .run(|scope| -> Result<()> {
                scope.result(shell::path(path));

                if config.dry_run {
                    return Ok(());
                }

                config
                    .fs
                    .remove_file(path)
                    .with_context(|| Message::RemovingFile(path.clone()))
            })?;
    }

    if task.exists {
        scope.result("already exists");
        return Ok(());
    }

    make_dir(scope, config, &task.to_path)?;

    // Planning can't tell if the path to the destination goes through a
    // directory which was yet to be made, like `new/../in`.
    if db.is_own_destination(&config.fs, &task.source, &task.to_path)? {
        scope.result("already in place");
        return Ok(());
    }

    let part_path = &task.part_path;

    let replacing = if task.replaces {
        ", replacing the existing file"
    } else {
        ""
    };

    match task.kind {
        TaskKind::Convert { to } => {
            write_through_part(scope, config, part_path, &task.to_path, || {
                convert(scope, config, db, meta, task, to)
            })?;

            scope.result(format_args!("converted from {source}{replacing}"));
        }
        TaskKind::Transfer { kind } => {
            let from = &task.source;

            let fs = &config.fs;
            let ops = &config.file_ops;
            let is_move = matches!(kind, TransferKind::Move);

            let renamed = is_move
                && (config.dry_run
                    || db.rename_to(fs, ops, from, &task.to_path, part_path, config.force)?);

            if renamed {
                scope.result(format_args!("{kind} from {source}{replacing}"));
            } else {
                let done = write_through_part(scope, config, part_path, &task.to_path, || {
                    if config.dry_run {
                        return Ok(kind);
                    }

                    match kind {
                        TransferKind::Link | TransferKind::Move => {
                            db.link_to(fs, ops, from, part_path)
                        }
                        TransferKind::Copy => db.copy_to(fs, from, part_path).map(|()| kind),
                    }
                })?;

                let mut removed = "";

                if is_move && let Some(file) = db.as_file(from)? {
                    match fs.remove_file(file) {
                        Ok(()) => removed = ", which was removed",
                        Err(e) => {
                            scope.warning(format_args!(
                                "Cannot remove {source}, which is now also {}: {e}",
                                shell::path(&task.to_path)
                            ));
                        }
                    }
                }

                scope.result(format_args!("{done} from {source}{removed}{replacing}"));
            }
        }
    }

    let mut list = List::default();
    list.push(Text::new().path(shell::path(&task.to_path).to_string()));
    scope.print(list);
    Ok(())
}

/// Has `write` make `part_path`, and renames that to `to_path`.
///
/// With `--force` an existing `to_path` is replaced in one step, so it is left
/// as it was if anything fails.
fn write_through_part<T>(
    scope: &Scope,
    config: &Config,
    part_path: &Path,
    to_path: &Path,
    write: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let result = write().and_then(|written| {
        scope.step("renaming").run(|_| {
            if config.dry_run {
                return Ok(written);
            }

            replace(&config.fs, part_path, to_path, config.force)?;
            Ok(written)
        })
    });

    if result.is_err() {
        discard_part(scope, config, part_path);
    }

    result
}

/// Converts the source of `task` into its partial file, and tags it if that is
/// not left to ffmpeg.
fn convert(
    scope: &Scope,
    config: &Config,
    db: &Db,
    meta: &HashMap<Source, Meta>,
    task: &Task,
    to: Format,
) -> Result<()> {
    let part_path = &task.part_path;

    scope
        .step("ffmpeg")
        .run(|scope| ffmpeg(scope, config, db, &task.source, part_path, to))?;

    if config.meta_internal {
        let step = scope.step("tagging");

        match meta.get(&task.source) {
            Some(meta) => step.run(|scope| -> Result<()> {
                if !config.dry_run {
                    meta.tag_file(&config.fs, to, part_path)?;
                }

                scope.result(format_args!("{} tags", meta.len()));
                Ok(())
            })?,
            None => step.skip("no tags"),
        }
    } else if to == Format::Ogg && !config.dry_run {
        add_cover(scope, config, db, meta, task, to)?;
    }

    Ok(())
}

/// Copies the cover, which ffmpeg can only write to ogg as a video.
fn add_cover(
    scope: &Scope,
    config: &Config,
    db: &Db,
    meta: &HashMap<Source, Meta>,
    task: &Task,
    to: Format,
) -> Result<()> {
    let read;

    let meta = match meta.get(&task.source) {
        Some(meta) => meta,
        None => match Meta::read(&config.fs, &task.source, db) {
            Ok(meta) => {
                read = meta;
                &read
            }
            Err(e) => {
                scope.warning(format_args!(
                    "Cannot read the tags of {}, so a cover it might have is left out: {e:#}",
                    db.describe(&task.source)?
                ));
                return Ok(());
            }
        },
    };

    let pictures = meta.pictures();

    if pictures.is_empty() {
        return Ok(());
    }

    scope
        .step("adding cover")
        .run(|_| meta::add_pictures(&config.fs, to, &task.part_path, pictures))
}

fn ffmpeg(
    scope: &Scope,
    config: &Config,
    db: &Db,
    source: &Source,
    part_path: &Path,
    to: Format,
) -> Result<()> {
    let mut command = ffmpeg_command(config, db, source, part_path, to)?;

    if config.dry_run {
        scope.output(format!("{}\n", FormatCommand(&command)));
        return Ok(());
    }

    let contents = match source {
        Source::Archive { archive, path } => Some(
            db.archive_contents(&config.fs, *archive, path)
                .context(Message::ReadingSourceContents)?,
        ),
        Source::File { .. } => None,
    };

    let process = scope
        .program(command.get_program(), command.get_args())
        .start();

    let (output, written) = (config.run_command)(&config.fs, &mut command, contents.as_deref())
        .with_context(|| Message::Running(config.ffmpeg.clone()))?;

    process.output(&output.stdout);
    process.output(&output.stderr);
    process.end(exit(output.status));

    if !output.status.success() {
        return Err(Error::from(Message::FfmpegFailed(output.status)));
    }

    // A process which exits early breaks the pipe, so this only matters if it
    // succeeded.
    written.context(Message::WritingStdin)?;
    Ok(())
}

fn ffmpeg_command(
    config: &Config,
    db: &Db,
    source: &Source,
    part_path: &Path,
    to: Format,
) -> Result<Command> {
    let from = db.ext(source)?.and_then(Format::from_ext);

    let mut command = Command::new(&config.ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error"]);

    // Archive sources are piped through stdin, which ffmpeg otherwise reads
    // commands from.
    match db.as_file(source)? {
        Some(file) => command.args(["-nostdin", "-i"]).arg(file_url(file)),
        None => command.args(["-i", "pipe:"]),
    };

    if !config.meta_internal {
        // The tags of an ogg file are those of its audio stream.
        let metadata = match from {
            Some(Format::Ogg) => "0:s:a:0",
            _ => "0",
        };

        command.args(["-map_metadata", metadata]);

        // The adts muxer writes no tags unless asked to.
        if to == Format::Aac {
            command.args(["-write_id3v2", "1"]);
        }
    }

    // A cover would be encoded as a video track.
    if to == Format::Ogg {
        command.arg("-vn");
    }

    to.bitrate(config, &mut command);
    command.args(["-f", to.ffmpeg_format()]);
    command.arg(file_url(part_path));
    Ok(command)
}

/// Keeps ffmpeg from taking the start of a path like `Disc: 1/a.flac` for a
/// protocol.
fn file_url(path: &Path) -> OsString {
    let mut url = OsString::from("file:");
    url.push(path);
    url
}

/// How a command is run, see [`run_command`].
///
/// The filesystem is for tests, where what is run in place of a command writes
/// to it. A command itself uses the real one.
pub(crate) type RunCommand =
    fn(&Filesystem, &mut Command, Option<&[u8]>) -> io::Result<(Output, io::Result<()>)>;

/// Runs `command` with what it prints captured, writing `input` to its stdin
/// if there is any. Also returns how writing the input went.
fn run_command(
    _: &Filesystem,
    command: &mut Command,
    input: Option<&[u8]>,
) -> io::Result<(Output, io::Result<()>)> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());

    let Some(input) = input else {
        let output = command.stdin(Stdio::null()).output()?;
        return Ok((output, Ok(())));
    };

    command.stdin(Stdio::piped());
    let mut child = command.spawn()?;
    let stdin = child.stdin.take();

    thread::scope(|threads| {
        let writer = threads.spawn(move || match stdin {
            Some(mut stdin) => stdin.write_all(input),
            None => Err(io::Error::other("stdin is not piped")),
        });

        let output = child.wait_with_output()?;

        let written = writer
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("writing panicked")));

        Ok((output, written))
    })
}

fn exit(status: ExitStatus) -> Exit {
    if let Some(code) = status.code() {
        return Exit::Code(code);
    }

    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return Exit::Signal(signal);
    }

    Exit::Unknown
}

/// Creates the directory `path` is to be written to, unless it exists.
fn make_dir(scope: &Scope, config: &Config, path: &Path) -> Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };

    if parent.components().next().is_none() || config.fs.is_dir(parent) {
        return Ok(());
    }

    scope.step("creating directory").run(|scope| -> Result<()> {
        scope.result(shell::path(parent));

        if config.dry_run {
            return Ok(());
        }

        config
            .fs
            .create_dir_all(parent)
            .with_context(|| Message::CreatingDirectory(parent.to_owned()))
    })
}

/// Removes the partial file of a failed task, warning if that fails.
fn discard_part(scope: &Scope, config: &Config, part_path: &Path) {
    if config.dry_run {
        return;
    }

    if let Err(e) = config.fs.remove_file(part_path)
        && e.kind() != io::ErrorKind::NotFound
    {
        scope.warning(format_args!(
            "Cannot remove {}: {e}",
            shell::path(part_path)
        ));
    }
}

/// Moves the sources of completed tasks to the trash with `--trash-source`,
/// and returns how many of how many could not be.
fn trash(scope: &Scope, config: &Config, tasks: &Tasks) -> Result<(usize, usize)> {
    if !config.trash_source {
        return Ok((0, 0));
    }

    // A source is trashed once, and only if every task reading it completed.
    // Trashing is meaningless for a source that was moved away.
    let mut sources = Vec::new();
    let mut trashable = HashMap::new();

    for task in &tasks.tasks {
        let Source::File { file } = task.source else {
            continue;
        };

        let ok = task.completed
            && !task.kind.is_move()
            // As when running the task, planning might not have known.
            && !tasks.db.is_own_destination(&config.fs, &task.source, &task.to_path)?;

        trashable
            .entry(file)
            .and_modify(|e: &mut bool| *e &= ok)
            .or_insert_with(|| {
                sources.push(file);
                ok
            });
    }

    let mut to_trash = Vec::new();
    let mut n = 0u32;

    for file in sources {
        if trashable.get(&file) != Some(&true) || tasks.keep_files.contains(&file) {
            continue;
        }

        let path = tasks.db.file(file)?;

        let name = match path.file_name() {
            Some(name) => name.to_owned(),
            None => {
                let name = OsString::from(format!("file{n}"));
                n = n.wrapping_add(1);
                name
            }
        };

        to_trash.push(Trash {
            path: path.to_owned(),
            name,
        });
    }

    if to_trash.is_empty() {
        return Ok((0, 0));
    }

    if !config.fs.is_dir(&config.trash) {
        scope
            .step("creating trash directory")
            .run(|scope| -> Result<()> {
                scope.result(shell::path(&config.trash));

                if config.dry_run {
                    return Ok(());
                }

                config
                    .fs
                    .create_dir_all(&config.trash)
                    .with_context(|| Message::CreatingDirectory(config.trash.clone()))
            })?;
    }

    let name = if config.dry_run {
        "trashing (dry run)"
    } else {
        "trashing"
    };

    let total = to_trash.len();
    let group = scope.group(name, total);
    let mut failed = 0usize;
    let mut trashed = HashSet::new();
    let mut taken = HashSet::new();

    for Trash { path, name } in to_trash {
        if scope.interrupt().is_set() {
            return Err(Error::from(Message::Interrupted));
        }

        let mut index = 0;
        let mut trash_path = free_trash_path(&config.fs, &config.trash, &name, &mut index, &taken)?;

        let result = group.task(shell::path(&path)).run(|scope| -> Result<()> {
            if !config.dry_run {
                move_to_trash(config, &path, &name, &mut index, &taken, &mut trash_path)?;
            }

            scope.result(format_args!("to {}", shell::path(&trash_path)));
            Ok(())
        });

        taken.insert(trash_path);

        if result.is_ok() {
            trashed.insert(path);
        } else {
            failed = failed.saturating_add(1);
        }
    }

    remove_empty_dirs(scope, config, trashed);
    Ok((failed, total))
}

fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        word.to_owned()
    } else {
        format!("{word}s")
    }
}

/// Moves `from` into the trash without ever replacing an existing file, by
/// hard-linking it to the first free name and then removing the source.
///
/// Where there are no hard links, the name is reserved with an empty file which
/// the source is then renamed over.
fn move_to_trash(
    config: &Config,
    from: &Path,
    name: &OsStr,
    index: &mut u32,
    taken: &HashSet<PathBuf>,
    to: &mut PathBuf,
) -> Result<()> {
    let fs = &config.fs;

    loop {
        let (e, message) = match (config.file_ops.hard_link)(fs, from, to) {
            Ok(()) => break,
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
                return Err(e).context(Message::TrashCrossesDevices);
            }
            Err(e) if is_link_unsupported(&e) => match fs.create_new(&*to) {
                Ok(_) => return rename_to_trash(fs, &config.file_ops, from, to),
                Err(e) => (e, Message::TrashReserve),
            },
            Err(e) => (e, Message::TrashLink),
        };

        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(e).context(message);
        }

        *to = free_trash_path(fs, &config.trash, name, index, taken)?;
    }

    if let Err(e) = fs.remove_file(from) {
        let _ = fs.remove_file(&*to);
        return Err(e).context(Message::TrashRemoveSource);
    }

    Ok(())
}

/// Renames `from` over the empty file at `to`, which is removed if that fails.
fn rename_to_trash(fs: &Filesystem, file_ops: &FileOps, from: &Path, to: &Path) -> Result<()> {
    let Err(e) = (file_ops.rename)(fs, from, to) else {
        return Ok(());
    };

    // A network filesystem can report a rename which was done as failed, and
    // then this is the source.
    if fs.symlink_metadata(from).is_ok() {
        let _ = fs.remove_file(to);
    }

    let message = match e.kind() {
        io::ErrorKind::CrossesDevices => Message::TrashCrossesDevices,
        _ => Message::TrashRename,
    };

    Err(e).context(message)
}

/// Returns the first `name`, `stem (N).ext`, ... in `trash` starting from
/// `index` which neither exists nor is taken by an earlier entry this run.
fn free_trash_path(
    fs: &Filesystem,
    trash: &Path,
    name: &OsStr,
    index: &mut u32,
    taken: &HashSet<PathBuf>,
) -> Result<PathBuf> {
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

        *index = index
            .checked_add(1)
            .with_context(|| Message::NoTrashName(name.to_owned()))?;

        if !taken.contains(&candidate) && fs.symlink_metadata(&candidate).is_err() {
            return Ok(candidate);
        }
    }
}

/// Removes directories left empty by trashing `gone`, deepest first. Only
/// directories strictly below the searched path a file was found under are
/// considered, so searched paths and anything above them are never removed.
///
/// In a dry run `gone` still exists on disk, so a directory counts as empty
/// when everything in it is planned to go.
fn remove_empty_dirs(scope: &Scope, config: &Config, mut gone: HashSet<PathBuf>) {
    let roots = config
        .paths
        .iter()
        .filter(|p| config.fs.is_dir(p))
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
            if roots.iter().any(|root| dir == **root) || !is_empty_dir(&config.fs, &dir, &gone) {
                continue;
            }

            if config.dry_run {
                scope.note(format_args!(
                    "would remove empty directory {}",
                    shell::path(&dir)
                ));
            } else if let Err(e) = config.fs.remove_dir(&dir) {
                let dir = shell::path(&dir);
                scope.warning(format_args!("Cannot remove empty directory {dir}: {e}"));
                continue;
            } else {
                scope.note(format_args!(
                    "removed empty directory {}",
                    shell::path(&dir)
                ));
            }

            gone.insert(dir);
        }
    }
}

/// Tests if `path` is a directory with nothing in it other than `gone`.
fn is_empty_dir(fs: &Filesystem, path: &Path, gone: &HashSet<PathBuf>) -> bool {
    let Ok(entries) = fs.read_dir(path) else {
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

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitStatus, Output};
    use std::{env, fs, io, process};

    use archive::Archive;
    use clap::Parser;
    use fanfare::Severity;
    use fanfare::testing::{Outcome, Recorder};
    use terrarium::{Filesystem, Memory};

    use crate::bitrates::Bitrates;
    use crate::condition::{Condition, FromCondition, ToCondition};
    use crate::config::{Config, FileOps, Source, SourceArchive};
    use crate::format::Format;
    use crate::shell::FormatCommand;
    use crate::tasks::{Exists, PathError, Task, TaskKind, Tasks, TransferKind, Unsupported};

    use super::{Audiovert, ffmpeg_command, report, run, task_name, write};

    fn config() -> Config {
        Config {
            bitrates: Bitrates::default(),
            conversion: Vec::new(),
            dry_run: false,
            run_command: |_, _, _| Err(io::Error::from(io::ErrorKind::NotFound)),
            ffmpeg: PathBuf::from("ffmpeg"),
            file_ops: FileOps::default(),
            force: false,
            forced_bitrates: Default::default(),
            fs: Filesystem::from(Memory::new()),
            keep_going: false,
            meta_dump_error: false,
            meta_dump: false,
            meta_internal: false,
            meta: true,
            part_ext: String::from("part"),
            paths: vec![PathBuf::from("in")],
            r#move: false,
            to_dir: Some(PathBuf::from("out")),
            trash_source: false,
            trash: PathBuf::from("trash"),
        }
    }

    fn file(tasks: &mut Tasks, path: &str) -> Source {
        Source::File {
            file: tasks.db.push_file(PathBuf::from(path)),
        }
    }

    #[test]
    fn findings_are_diagnostics() {
        let config = config();
        let mut tasks = Tasks::new();

        let source = file(&mut tasks, "in/cover.jpg");

        tasks.unsupported.push(Unsupported {
            source,
            ext: String::from("jpg"),
        });

        let source = file(&mut tasks, "in/b.flac");

        tasks.errors.push(PathError {
            notes: vec![String::from("missing year")],
            hint: Some("pass `--meta-dump-error` to see the tags it has"),
            ..PathError::new(source, "Missing tags which are needed by `--meta`")
        });

        let source = file(&mut tasks, "in/c.flac");

        tasks.tasks.push(Task {
            kind: TaskKind::Convert { to: Format::Mp3 },
            source,
            to_path: PathBuf::from("out/c.mp3"),
            part_path: PathBuf::from("out/c.mp3.part"),
            replaces: false,
            exists: false,
            completed: false,
            pre_remove: Vec::new(),
        });

        let source = file(&mut tasks, "in/d.mp3");

        tasks.tasks.push(Task {
            kind: TaskKind::Transfer {
                kind: TransferKind::Link,
            },
            source: source.clone(),
            to_path: PathBuf::from("out/d.mp3"),
            part_path: PathBuf::from("out/d.mp3.part"),
            replaces: false,
            exists: true,
            completed: true,
            pre_remove: Vec::new(),
        });

        tasks.already_exists.push(Exists {
            source,
            path: PathBuf::from("out/d.mp3"),
        });

        let recorder = Recorder::new();

        let errors = recorder
            .step("scanning")
            .run(|scope| report(scope, &config, &mut tasks))
            .unwrap();

        let described = recorder.end();
        assert_eq!(errors, 1);

        let scanning = described.task("scanning");
        assert_eq!(scanning.result(), Some("1 task, 1 already exists"));
        assert_eq!(scanning.output(), b"out/d.mp3 exists (from in/d.mp3)\n");

        let diagnostics = described.diagnostics();
        assert_eq!(diagnostics.len(), 2);

        assert_eq!(diagnostics[0].severity(), Severity::Warning);
        assert_eq!(diagnostics[0].message(), "Unsupported extension `jpg`");
        assert_eq!(diagnostics[0].file(), Some("in/cover.jpg"));

        assert_eq!(diagnostics[1].severity(), Severity::Error);
        assert_eq!(
            diagnostics[1].message(),
            "Missing tags which are needed by `--meta`"
        );
        assert_eq!(diagnostics[1].file(), Some("in/b.flac"));
        assert_eq!(diagnostics[1].notes(), ["missing year"]);
        assert_eq!(
            diagnostics[1].hints(),
            ["pass `--meta-dump-error` to see the tags it has"]
        );
    }

    #[test]
    fn tasks_are_named_inside_of_to() {
        let mut config = config();
        let path = Path::new("out/Artist/a.mp3");
        assert_eq!(task_name(&config, path).to_string(), "Artist/a.mp3");

        config.to_dir = None;
        assert_eq!(task_name(&config, path).to_string(), "out/Artist/a.mp3");
    }

    const FORMATS: [Format; 5] = [
        Format::Aac,
        Format::Flac,
        Format::Mp3,
        Format::Ogg,
        Format::Wav,
    ];

    #[test]
    fn ffmpeg_arguments() {
        for from in FORMATS {
            for to in FORMATS {
                for meta_internal in [false, true] {
                    let config = Config {
                        meta_internal,
                        ..config()
                    };

                    let mut tasks = Tasks::new();
                    let source = file(&mut tasks, &format!("Disc: 1/a.{from}"));
                    let part = PathBuf::from(format!("Out: 1/a.{to}.part"));

                    let command = ffmpeg_command(&config, &tasks.db, &source, &part, to).unwrap();

                    let input = format!("file:Disc: 1/a.{from}");
                    let output = format!("file:Out: 1/a.{to}.part");

                    let mut expected = vec!["-hide_banner", "-loglevel", "error", "-nostdin"];
                    expected.extend(["-i", &input]);

                    if !meta_internal {
                        let from_stream = from == Format::Ogg;
                        let metadata = if from_stream { "0:s:a:0" } else { "0" };
                        expected.extend(["-map_metadata", metadata]);

                        if to == Format::Aac {
                            expected.extend(["-write_id3v2", "1"]);
                        }
                    }

                    expected.extend(match to {
                        Format::Aac => &["-ab", "192k", "-f", "adts"][..],
                        Format::Flac => &["-f", "flac"],
                        Format::Mp3 => &["-ab", "320k", "-f", "mp3"],
                        Format::Ogg => &["-vn", "-ab", "192k", "-f", "ogg"],
                        Format::Wav => &["-f", "wav"],
                    });

                    expected.push(&output);
                    assert_eq!(command.get_args().collect::<Vec<_>>(), expected);
                }
            }
        }
    }

    #[test]
    fn ffmpeg_arguments_of_archive() {
        let mut tasks = Tasks::new();

        let archive = tasks.db.push_archive(SourceArchive {
            kind: Archive::Zip,
            path: PathBuf::from("in/a.zip"),
        });

        let source = Source::Archive {
            archive,
            path: "a.ogg".into(),
        };

        let part = Path::new("out/what? *.mp3.part");
        let command = ffmpeg_command(&config(), &tasks.db, &source, part, Format::Mp3).unwrap();

        assert_eq!(
            FormatCommand(&command).to_string(),
            "ffmpeg -hide_banner -loglevel error -i pipe: -map_metadata 0:s:a:0 -ab 320k -f mp3 \
             'file:out/what? *.mp3.part'"
        );
    }

    /// A filesystem in memory with a source in `in`, and an existing destination
    /// in `out`.
    struct Dir {
        fs: Filesystem,
        memory: Memory,
        root: PathBuf,
        /// The paths to search, which is `in` to begin with.
        paths: Vec<PathBuf>,
    }

    impl Dir {
        fn new(source: &str, existing: &str) -> Self {
            Self::new_in(Memory::new(), source, existing)
        }

        fn new_in(memory: Memory, source: &str, existing: &str) -> Self {
            let root = memory.current_dir().unwrap();

            let dir = Self {
                fs: Filesystem::from(memory.clone()),
                memory,
                paths: vec![root.join("in")],
                root,
            };

            dir.fs.create_dir_all(dir.path("in")).unwrap();
            dir.fs.create_dir_all(dir.path("out")).unwrap();
            dir.fs.write(dir.path(source), "new").unwrap();
            dir.fs.write(dir.path(existing), "old").unwrap();
            dir
        }

        /// The path of `path`, which is separated by `/` on any platform.
        fn path(&self, path: &str) -> PathBuf {
            let mut out = self.root.clone();
            out.extend(path.split('/'));
            out
        }

        fn read(&self, path: &str) -> String {
            self.fs.read_to_string(self.path(path)).unwrap()
        }

        fn list(&self, path: &str) -> Vec<String> {
            let mut names = self
                .fs
                .read_dir(self.path(path))
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect::<Vec<_>>();
            names.sort();
            names
        }

        /// A configuration with `--force` which makes mp3 files.
        fn config(&self) -> Config {
            Config {
                conversion: vec![
                    Condition::FromTo {
                        from: FromCondition::Exact(Format::Flac),
                        to: ToCondition::Exact(Format::Mp3),
                    },
                    Condition::FromTo {
                        from: FromCondition::Exact(Format::Mp3),
                        to: ToCondition::Same,
                    },
                ],
                force: true,
                fs: self.fs.clone(),
                meta: false,
                paths: self.paths.clone(),
                to_dir: Some(self.path("out")),
                ..config()
            }
        }
    }

    /// Plans tasks, calls `between`, and runs them. Returns how many of how
    /// many failed.
    fn plan_and_write(config: &Config, between: impl FnOnce()) -> (usize, usize) {
        let recorder = Recorder::new();
        let mut tasks = Tasks::new();

        recorder
            .step("scanning")
            .run(|scope| config.populate(scope, &mut tasks))
            .unwrap();

        between();

        recorder
            .step("running")
            .run(|scope| write(scope, config, &mut tasks))
            .unwrap()
    }

    /// The path in an argument which has a `file:` prefix.
    fn file_arg(arg: &OsStr) -> &Path {
        Path::new(arg.to_str().unwrap().strip_prefix("file:").unwrap())
    }

    fn output_path(command: &Command) -> &Path {
        file_arg(command.get_args().last().unwrap())
    }

    fn write_output(
        fs: &Filesystem,
        command: &Command,
        status: ExitStatus,
    ) -> io::Result<(Output, io::Result<()>)> {
        fs.write(output_path(command), "converted")?;

        let output = Output {
            status,
            stdout: Vec::new(),
            stderr: Vec::new(),
        };

        Ok((output, Ok(())))
    }

    fn failure() -> ExitStatus {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;

        ExitStatus::from_raw(256)
    }

    #[test]
    fn forced_conversion_replaces_destination() {
        let dir = Dir::new("in/x.flac", "out/x.mp3");
        dir.fs.write(dir.path("out/x.mp3.part"), "stale").unwrap();

        let config = Config {
            run_command: |fs, command, _| {
                assert!(!fs.exists(output_path(command)));
                write_output(fs, command, ExitStatus::default())
            },
            ..dir.config()
        };

        assert_eq!(plan_and_write(&config, || {}), (0, 1));
        assert_eq!(dir.read("out/x.mp3"), "converted");
        assert_eq!(dir.list("out"), ["x.mp3"]);
    }

    #[test]
    fn failed_conversion_keeps_destination() {
        let dir = Dir::new("in/x.flac", "out/x.mp3");

        // ffmpeg is missing.
        assert_eq!(plan_and_write(&dir.config(), || {}), (1, 1));
        assert_eq!(dir.read("out/x.mp3"), "old");

        let config = Config {
            run_command: |fs, command, _| write_output(fs, command, failure()),
            ..dir.config()
        };

        assert_eq!(plan_and_write(&config, || {}), (1, 1));
        assert_eq!(dir.read("out/x.mp3"), "old");
        assert_eq!(dir.list("out"), ["x.mp3"]);
    }

    #[test]
    fn forced_link_replaces_destination() {
        let dir = Dir::new("in/x.mp3", "out/x.mp3");

        // The second time, the destination is already a link to the source.
        for _ in 0..2 {
            assert_eq!(plan_and_write(&dir.config(), || {}), (0, 1));
            assert_eq!(dir.read("out/x.mp3"), "new");
            assert_eq!(dir.list("out"), ["x.mp3"]);
            assert_eq!(dir.list("in"), ["x.mp3"]);
        }
    }

    #[test]
    fn failed_transfer_keeps_destination() {
        for r#move in [false, true] {
            let dir = Dir::new("in/x.mp3", "out/x.mp3");

            let config = Config {
                r#move,
                ..dir.config()
            };

            let remove = || dir.fs.remove_file(dir.path("in/x.mp3")).unwrap();
            assert_eq!(plan_and_write(&config, remove), (1, 1));
            assert_eq!(dir.read("out/x.mp3"), "old");
            assert_eq!(dir.list("out"), ["x.mp3"]);
        }
    }

    #[test]
    fn forced_move_replaces_destination() {
        for linked in [false, true] {
            let dir = Dir::new("in/x.mp3", "out/x.mp3");

            if linked {
                dir.fs.remove_file(dir.path("out/x.mp3")).unwrap();
                dir.fs
                    .hard_link(dir.path("in/x.mp3"), dir.path("out/x.mp3"))
                    .unwrap();
            }

            let config = Config {
                r#move: true,
                ..dir.config()
            };

            assert_eq!(plan_and_write(&config, || {}), (0, 1));
            assert_eq!(dir.read("out/x.mp3"), "new");
            assert_eq!(dir.list("out"), ["x.mp3"]);
            assert!(dir.list("in").is_empty());
        }
    }

    fn crosses(_: &Filesystem, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::CrossesDevices))
    }

    /// What Linux gives for a link on a filesystem without hard links.
    fn denied(_: &Filesystem, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    }

    /// What happens if the destination is on another filesystem.
    fn crosses_devices() -> FileOps {
        FileOps {
            hard_link: crosses,
            rename: crosses,
        }
    }

    /// Calls `then` right before the first change to `memory` for which `when`
    /// is true. A change which that makes fail is this one.
    fn before_change(
        memory: &Memory,
        when: impl Fn(&Memory) -> bool + Send + 'static,
        then: impl FnOnce(&Memory) + Send + 'static,
    ) {
        memory.later(0, |memory| {
            if when(memory) {
                then(memory);
            } else {
                before_change(memory, when, then);
            }
        });
    }

    /// Long enough to not be copied in one go.
    fn long() -> String {
        "new".repeat(10000)
    }

    /// Runs out of space once a part of [`long`] is written to `part`.
    fn fail_midway(dir: &Dir, part: &str) {
        let part = dir.path(part);

        before_change(
            &dir.memory,
            move |fs| fs.metadata(&part).is_ok_and(|m| m.len() > 0),
            |fs| _ = fs.fail(0, 1),
        );
    }

    /// Runs `config`, which has a single task, and returns its result and the
    /// messages of its warnings.
    fn run_one(config: &Config) -> (String, Vec<String>) {
        let recorder = Recorder::new();

        recorder
            .step("running")
            .run(|scope| run(scope, config))
            .unwrap();

        let described = recorder.end();
        let task = described.task("x.mp3");

        let messages = described
            .warnings()
            .iter()
            .map(|d| d.message().to_owned())
            .collect();

        (task.result().unwrap().to_owned(), messages)
    }

    #[test]
    fn transfers_to_another_filesystem_are_copied() {
        for r#move in [false, true] {
            for force in [false, true] {
                let existing = if force { "out/x.mp3" } else { "out/y.mp3" };
                let dir = Dir::new("in/x.mp3", existing);

                let source = dir.fs.metadata(dir.path("in/x.mp3")).unwrap();
                let mut permissions = source.permissions();
                permissions.set_readonly(true);
                dir.fs
                    .set_permissions(dir.path("in/x.mp3"), permissions)
                    .unwrap();

                let config = Config {
                    file_ops: crosses_devices(),
                    force,
                    r#move,
                    ..dir.config()
                };

                let (result, messages) = run_one(&config);
                assert!(result.starts_with("copied from "), "{result}");
                assert_eq!(result.contains(", which was removed"), r#move, "{result}");
                assert!(messages.is_empty(), "{messages:?}");

                assert_eq!(dir.read("out/x.mp3"), "new");
                assert!(!dir.list("out").contains(&String::from("x.mp3.part")));
                assert_eq!(dir.list("in").is_empty(), r#move);

                let copied = dir.fs.metadata(dir.path("out/x.mp3")).unwrap();
                assert_eq!(copied.modified().unwrap(), source.modified().unwrap());
                assert!(copied.permissions().readonly());
            }
        }
    }

    #[test]
    fn source_is_copied_if_it_cannot_be_hard_linked() {
        for is_denied in [false, true] {
            for copy_fails in [false, true] {
                let dir = Dir::new("in/x.mp3", "out/x.mp3");
                dir.fs.write(dir.path("in/x.mp3"), long()).unwrap();

                let mut config = dir.config();

                if is_denied {
                    config.file_ops.hard_link = denied;
                } else {
                    dir.memory.basic(true);
                }

                if copy_fails {
                    fail_midway(&dir, "out/x.mp3.part");
                }

                assert_eq!(plan_and_write(&config, || {}), (usize::from(copy_fails), 1));
                assert_eq!(dir.memory.fail(0, 0), copy_fails);

                let expected = if copy_fails { "old" } else { &long() };
                assert_eq!(dir.read("out/x.mp3"), expected);
                assert_eq!(dir.list("out"), ["x.mp3"]);
                assert_eq!(dir.read("in/x.mp3"), long());
            }
        }
    }

    #[test]
    fn copied_source_which_cannot_be_removed_is_reported() {
        let dir = Dir::new("in/x.mp3", "out/x.mp3");
        let copied = dir.path("out/x.mp3");

        // Once the copy is renamed, what is left of its partial file is removed
        // first, and then the source.
        before_change(
            &dir.memory,
            move |fs| fs.read(&copied).is_ok_and(|copied| copied == b"new"),
            |fs| _ = fs.fail(1, 1),
        );

        let config = Config {
            file_ops: crosses_devices(),
            r#move: true,
            ..dir.config()
        };

        let (result, messages) = run_one(&config);
        assert!(result.starts_with("copied from "), "{result}");
        assert!(!result.contains("removed"), "{result}");
        assert_eq!(messages.len(), 1);
        assert!(messages[0].starts_with("Cannot remove "), "{messages:?}");
        assert_eq!(dir.read("out/x.mp3"), "new");
        assert_eq!(dir.read("in/x.mp3"), "new");
        assert_eq!(dir.list("out"), ["x.mp3"]);
    }

    #[test]
    fn copy_which_fails_midway_leaves_nothing_behind() {
        for r#move in [false, true] {
            for force in [false, true] {
                let existing = if force { "out/x.mp3" } else { "out/y.mp3" };
                let dir = Dir::new("in/x.mp3", existing);
                dir.fs.write(dir.path("in/x.mp3"), long()).unwrap();
                fail_midway(&dir, "out/x.mp3.part");

                let config = Config {
                    file_ops: crosses_devices(),
                    force,
                    r#move,
                    ..dir.config()
                };

                assert_eq!(plan_and_write(&config, || {}), (1, 1));
                assert!(dir.memory.fail(0, 0));
                assert_eq!(dir.read(existing), "old");
                assert_eq!(dir.list("out").len(), 1);
                assert_eq!(dir.read("in/x.mp3"), long());
            }
        }
    }

    #[test]
    fn archive_copy_which_fails_leaves_nothing_behind() {
        // A zip archive of `x.mp3`, which contains "new".
        const ZIP: &[u8] = b"\
        PK\x03\x04\x14\x00\x00\x00\x00\x00\x00\x00!\x00ED\xe3k\x03\x00\x00\x00\x03\x00\x00\x00\x05\x00\x00\x00x.mp3new\
        PK\x01\x02\x14\x03\x14\x00\x00\x00\x00\x00\x00\x00!\x00ED\xe3k\x03\x00\x00\x00\x03\x00\x00\x00\x05\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x80\x01\x00\x00\x00\x00x.mp3\
        PK\x05\x06\x00\x00\x00\x00\x01\x00\x01\x003\x00\x00\x00&\x00\x00\x00\x00\x00\
        ";

        for (fails, force) in [(true, false), (true, true), (false, false), (false, true)] {
            let existing = if force { "out/z/x.mp3" } else { "out/z/y.mp3" };
            let dir = Dir::new("in/z.zip", "out/y.mp3");
            dir.fs.write(dir.path("in/z.zip"), ZIP).unwrap();
            dir.fs.create_dir_all(dir.path("out/z")).unwrap();
            dir.fs.write(dir.path(existing), "old").unwrap();

            let config = Config {
                force,
                ..dir.config()
            };

            if fails {
                // The entry is written in one go, after its file is made.
                let part = dir.path("out/z/x.mp3.part");
                before_change(
                    &dir.memory,
                    move |fs| fs.exists(&part),
                    |fs| _ = fs.fail(0, 1),
                );
            }

            assert_eq!(plan_and_write(&config, || {}), (usize::from(fails), 1));
            assert_eq!(dir.memory.fail(0, 0), fails);

            if fails {
                assert_eq!(dir.read(existing), "old");
                assert_eq!(dir.list("out/z").len(), 1);
            } else {
                assert_eq!(dir.read("out/z/x.mp3"), "new");
                assert!(!dir.fs.exists(dir.path("out/z/x.mp3.part")));
            }
        }
    }

    #[test]
    fn symlinked_source_is_resolved() {
        for crosses in [false, true] {
            for r#move in [false, true] {
                let dir = Dir::new("in/y.txt", "out/y.mp3");
                dir.fs.create_dir_all(dir.path("store")).unwrap();
                dir.fs.write(dir.path("store/x.mp3"), "stored").unwrap();

                let target = Path::new("..").join("store").join("x.mp3");
                dir.fs.symlink(target, dir.path("in/x.mp3")).unwrap();

                let config = Config {
                    file_ops: if crosses {
                        crosses_devices()
                    } else {
                        FileOps::default()
                    },
                    r#move,
                    ..dir.config()
                };

                assert_eq!(plan_and_write(&config, || {}), (0, 1));

                let metadata = dir.fs.symlink_metadata(dir.path("out/x.mp3")).unwrap();
                assert!(metadata.is_file());
                assert_eq!(dir.read("out/x.mp3"), "stored");
                assert_eq!(dir.list("out"), ["x.mp3", "y.mp3"]);
                assert_eq!(dir.read("store/x.mp3"), "stored");
                assert_eq!(dir.list("in").len(), if r#move { 1 } else { 2 });
            }
        }
    }

    #[test]
    fn dangling_destination_is_only_replaced_by_force() {
        for source in ["in/x.flac", "in/x.mp3"] {
            for r#move in [false, true] {
                for force in [false, true] {
                    let dir = Dir::new(source, "out/y.mp3");
                    dir.fs.create_dir_all(dir.path("trash")).unwrap();
                    dir.fs
                        .symlink("missing.mp3", dir.path("out/x.mp3"))
                        .unwrap();

                    run_all(Config {
                        force,
                        r#move,
                        trash_source: true,
                        trash: dir.path("trash"),
                        ..dir.config()
                    });

                    let is_symlink = dir
                        .fs
                        .symlink_metadata(dir.path("out/x.mp3"))
                        .unwrap()
                        .is_symlink();

                    assert_eq!(is_symlink, !force);
                    assert_eq!(dir.list("out"), ["x.mp3", "y.mp3"]);
                    // The source is all there is, so it must not be trashed.
                    assert_eq!(dir.fs.exists(dir.path(source)), !force);
                }
            }
        }
    }

    #[test]
    fn destination_made_after_planning_is_only_replaced_by_force() {
        for source in ["in/x.flac", "in/x.mp3"] {
            for r#move in [false, true] {
                for force in [false, true] {
                    let dir = Dir::new(source, "out/y.mp3");

                    let config = Config {
                        run_command: |fs, command, _| {
                            write_output(fs, command, ExitStatus::default())
                        },
                        force,
                        r#move,
                        ..dir.config()
                    };

                    let make = || dir.fs.write(dir.path("out/x.mp3"), "made").unwrap();
                    let failed = usize::from(!force);
                    assert_eq!(plan_and_write(&config, make), (failed, 1));
                    assert_eq!(dir.read("out/x.mp3") == "made", !force);
                    assert_eq!(dir.list("out"), ["x.mp3", "y.mp3"]);

                    if !force {
                        assert_eq!(dir.read(source), "new");
                    }
                }
            }
        }
    }

    #[test]
    fn dry_run_changes_nothing() {
        for source in ["in/x.flac", "in/x.mp3"] {
            let dir = Dir::new(source, "out/x.mp3");
            dir.fs.write(dir.path("out/x.mp3.part"), "stale").unwrap();

            let config = Config {
                dry_run: true,
                ..dir.config()
            };

            assert_eq!(plan_and_write(&config, || {}), (0, 1));
            assert_eq!(dir.read("out/x.mp3"), "old");
            assert_eq!(dir.read("out/x.mp3.part"), "stale");
        }
    }

    /// Converts to mp3 by writing "converted" in place of running ffmpeg.
    fn run_all(mut config: Config) {
        config.run_command = |fs, command, _| write_output(fs, command, ExitStatus::default());

        let recorder = Recorder::new();

        recorder
            .step("running")
            .run(|scope| run(scope, &config))
            .unwrap();
    }

    #[test]
    fn source_is_its_own_destination() {
        let dir = Dir::new("in/x.mp3", "out/y.mp3");
        dir.fs.create_dir_all(dir.path("trash")).unwrap();

        for to_dir in ["in", "out/../in"] {
            for (force, r#move) in [(false, false), (true, false), (true, true)] {
                let config = Config {
                    force,
                    r#move,
                    to_dir: Some(dir.path(to_dir)),
                    trash_source: true,
                    trash: dir.path("trash"),
                    ..dir.config()
                };

                assert_eq!(plan_and_write(&config, || {}), (0, 0), "{to_dir}");
                run_all(config);
                assert_eq!(dir.read("in/x.mp3"), "new");
                assert_eq!(dir.list("in"), ["x.mp3"]);
                assert!(dir.list("trash").is_empty());
            }
        }
    }

    #[test]
    fn source_is_kept_if_destination_path_is_made_by_the_run() {
        let dir = Dir::new("in/x.mp3", "out/y.mp3");
        dir.fs.create_dir_all(dir.path("trash")).unwrap();

        run_all(Config {
            to_dir: Some(dir.path("new/../in")),
            trash_source: true,
            trash: dir.path("trash"),
            ..dir.config()
        });

        assert_eq!(dir.read("in/x.mp3"), "new");
        assert_eq!(dir.list("in"), ["x.mp3"]);
        assert!(dir.list("trash").is_empty());
    }

    #[test]
    fn destination_path_made_by_the_run_can_be_the_source() {
        for r#move in [false, true] {
            for force in [false, true] {
                let dir = Dir::new("in/x.mp3", "out/y.mp3");

                let config = Config {
                    force,
                    r#move,
                    to_dir: Some(dir.path("new/../in")),
                    ..dir.config()
                };

                let (result, messages) = run_one(&config);
                assert_eq!(result, "already in place");
                assert!(messages.is_empty(), "{messages:?}");
                assert_eq!(dir.read("in/x.mp3"), "new");
                assert_eq!(dir.list("in"), ["x.mp3"]);
            }
        }
    }

    /// Moves flac files and converts them to mp3.
    fn move_and_convert(dir: &Dir) -> Config {
        let mut config = Config {
            run_command: |fs, command, _| {
                let mut args = command.get_args().skip_while(|arg| *arg != "-i");
                assert!(fs.exists(file_arg(args.nth(1).unwrap())));
                write_output(fs, command, ExitStatus::default())
            },
            r#move: true,
            ..dir.config()
        };

        config.conversion.push(Condition::Same);
        config
    }

    #[test]
    fn source_is_moved_after_it_is_converted() {
        let dir = Dir::new("in/x.flac", "out/y.mp3");

        assert_eq!(plan_and_write(&move_and_convert(&dir), || {}), (0, 2));
        assert_eq!(dir.read("out/x.flac"), "new");
        assert_eq!(dir.read("out/x.mp3"), "converted");
        assert!(dir.list("in").is_empty());
    }

    #[test]
    fn source_is_not_moved_if_converting_it_fails() {
        for trash_source in [false, true] {
            let dir = Dir::new("in/x.flac", "out/y.mp3");
            dir.fs.create_dir_all(dir.path("trash")).unwrap();
            dir.fs.write(dir.path("in/z.mp3"), "other").unwrap();

            let config = Config {
                run_command: |fs, command, _| write_output(fs, command, failure()),
                trash_source,
                trash: dir.path("trash"),
                ..move_and_convert(&dir)
            };

            let recorder = Recorder::new();

            let error = recorder
                .step("running")
                .run(|scope| run(scope, &config))
                .unwrap_err();

            assert_eq!(error.to_string(), "1 of 3 tasks failed");

            let described = recorder.end();

            let Outcome::Skipped(reason) = described.task("x.flac").outcome() else {
                panic!("the move was not skipped");
            };

            assert!(reason.contains("x.flac is left in place"), "{reason}");

            assert_eq!(dir.read("in/x.flac"), "new");
            assert_eq!(dir.list("in"), ["x.flac"]);
            assert_eq!(dir.list("out"), ["y.mp3", "z.mp3"]);
            assert!(dir.list("trash").is_empty());

            // Running it again finishes the job.
            assert_eq!(plan_and_write(&move_and_convert(&dir), || {}), (0, 2));
            assert_eq!(dir.list("out"), ["x.flac", "x.mp3", "y.mp3", "z.mp3"]);
            assert!(dir.list("in").is_empty());
        }
    }

    #[test]
    fn source_is_not_moved_if_another_output_is_not_planned() {
        let dir = Dir::new("in/x.flac", "out/y.mp3");
        // Has the same output, and might be walked before or after the other.
        dir.fs.write(dir.path("in/x.wav"), "wav").unwrap();

        let mut config = move_and_convert(&dir);

        config.conversion.push(Condition::FromTo {
            from: FromCondition::Exact(Format::Wav),
            to: ToCondition::Exact(Format::Mp3),
        });

        assert_eq!(plan_and_write(&config, || {}), (0, 3));
        assert_eq!(dir.read("out/x.mp3"), "converted");
        assert_eq!(dir.list("in").len(), 1);
        assert_eq!(dir.list("out").len(), 3);
    }

    #[test]
    fn same_rule_keeps_source_from_trash() {
        for same in [false, true] {
            let dir = Dir::new("in/x.flac", "out/y.mp3");
            dir.fs.create_dir_all(dir.path("trash")).unwrap();

            let mut config = Config {
                to_dir: None,
                trash_source: true,
                trash: dir.path("trash"),
                ..dir.config()
            };

            if same {
                config.conversion.push(Condition::Same);
            }

            run_all(config);
            assert_eq!(dir.read("in/x.mp3"), "converted");

            if same {
                assert_eq!(dir.list("in"), ["x.flac", "x.mp3"]);
                assert!(dir.list("trash").is_empty());
            } else {
                assert_eq!(dir.list("in"), ["x.mp3"]);
                assert_eq!(dir.list("trash"), ["x.flac"]);
            }
        }
    }

    /// Converts `in/x.flac` and trashes it, and returns the error if any.
    fn convert_and_trash(dir: &Dir, file_ops: FileOps) -> Option<String> {
        dir.fs.create_dir_all(dir.path("trash")).unwrap();
        dir.fs.write(dir.path("trash/x.flac"), "trashed").unwrap();

        let config = Config {
            run_command: |fs, command, _| write_output(fs, command, ExitStatus::default()),
            file_ops,
            trash_source: true,
            trash: dir.path("trash"),
            ..dir.config()
        };

        let result = Recorder::new()
            .step("running")
            .run(|scope| run(scope, &config));

        assert_eq!(dir.read("out/x.mp3"), "converted");
        assert_eq!(dir.read("trash/x.flac"), "trashed");
        result.err().map(|e| e.to_string())
    }

    #[test]
    fn source_is_trashed_without_hard_links() {
        for is_denied in [false, true] {
            let dir = Dir::new("in/x.flac", "out/y.mp3");
            let mut file_ops = FileOps::default();

            if is_denied {
                file_ops.hard_link = denied;
            } else {
                dir.memory.basic(true);
            }

            assert_eq!(convert_and_trash(&dir, file_ops), None);
            assert!(dir.list("in").is_empty());
            assert_eq!(dir.list("trash"), ["x (1).flac", "x.flac"]);
            assert_eq!(dir.read("trash/x (1).flac"), "new");
        }
    }

    #[test]
    fn name_taken_in_the_trash_is_not_replaced() {
        let dir = Dir::new("in/x.flac", "out/y.mp3");

        let file_ops = FileOps {
            // Something else takes the name which was free just before.
            hard_link: |fs, from, to| {
                if to.ends_with("x (1).flac") {
                    fs.write(to, "other")?;
                }

                denied(fs, from, to)
            },
            ..FileOps::default()
        };

        assert_eq!(convert_and_trash(&dir, file_ops), None);
        assert!(dir.list("in").is_empty());
        assert_eq!(dir.list("trash"), ["x (1).flac", "x (2).flac", "x.flac"]);
        assert_eq!(dir.read("trash/x (1).flac"), "other");
        assert_eq!(dir.read("trash/x (2).flac"), "new");
    }

    /// Has no hard links, and calls `then` right before the source is renamed
    /// over the name which was reserved for it in the trash.
    fn before_trash_rename(dir: &Dir, then: impl FnOnce(&Memory) + Send + 'static) {
        let reserved = dir.path("trash/x (1).flac");
        dir.memory.basic(true);
        before_change(&dir.memory, move |fs| fs.exists(&reserved), then);
    }

    #[test]
    fn source_which_cannot_be_trashed_is_kept() {
        let link_crosses = FileOps {
            hard_link: crosses,
            ..FileOps::default()
        };

        let rename_crosses = FileOps {
            rename: crosses,
            ..FileOps::default()
        };

        let cases = [
            (FileOps::default(), true),
            (rename_crosses, false),
            // This is not worked around by renaming.
            (link_crosses, false),
        ];

        for (file_ops, rename_fails) in cases {
            let dir = Dir::new("in/x.flac", "out/y.mp3");

            before_trash_rename(&dir, move |fs| {
                if rename_fails {
                    _ = fs.fail(0, 1);
                }
            });

            assert_eq!(
                convert_and_trash(&dir, file_ops).as_deref(),
                Some("1 of 1 files could not be trashed")
            );

            assert_eq!(dir.memory.fail(0, 0), rename_fails);
            assert_eq!(dir.read("in/x.flac"), "new");
            assert_eq!(dir.list("trash"), ["x.flac"]);
        }
    }

    #[test]
    fn source_is_kept_in_the_trash_if_its_rename_is_reported_as_failed() {
        let dir = Dir::new("in/x.flac", "out/y.mp3");
        let from = dir.path("in/x.flac");
        let to = dir.path("trash/x (1).flac");

        before_trash_rename(&dir, move |fs| {
            fs.rename(from, to).unwrap();
            _ = fs.fail(0, 1);
        });

        assert!(convert_and_trash(&dir, FileOps::default()).is_some());
        assert!(dir.memory.fail(0, 0));
        assert!(dir.list("in").is_empty());
        assert_eq!(dir.read("trash/x (1).flac"), "new");
    }

    #[test]
    fn hard_linked_destination_lets_source_be_trashed() {
        let dir = Dir::new("in/x.mp3", "out/y.mp3");
        dir.fs.create_dir_all(dir.path("trash")).unwrap();
        dir.fs
            .hard_link(dir.path("in/x.mp3"), dir.path("out/x.mp3"))
            .unwrap();

        run_all(Config {
            force: false,
            trash_source: true,
            trash: dir.path("trash"),
            ..dir.config()
        });

        assert_eq!(dir.read("out/x.mp3"), "new");
        assert!(dir.list("in").is_empty());
        assert_eq!(dir.list("trash"), ["x.mp3"]);
    }

    #[test]
    fn symlinks_between_source_and_destination_are_kept() {
        for (file, link) in [("in/x.mp3", "out/x.mp3"), ("out/x.mp3", "in/x.mp3")] {
            let dir = Dir::new(file, "out/y.mp3");
            dir.fs.create_dir_all(dir.path("trash")).unwrap();
            dir.fs.symlink(dir.path(file), dir.path(link)).unwrap();

            for force in [false, true] {
                // With `--force`, a link to the source is replaced by the file.
                if force && link == "out/x.mp3" {
                    continue;
                }

                run_all(Config {
                    force,
                    trash_source: true,
                    trash: dir.path("trash"),
                    ..dir.config()
                });

                assert_eq!(dir.read("in/x.mp3"), "new");
                assert_eq!(dir.read("out/x.mp3"), "new");
                assert!(dir.list("trash").is_empty());
            }
        }
    }

    #[test]
    fn source_differs_from_destination_in_case() {
        for (force, ignores_case) in [(false, false), (false, true), (true, false), (true, true)] {
            let memory = Memory::new();
            memory.case_sensitive(!ignores_case);

            let dir = Dir::new_in(memory, "in/x.MP3", "out/y.mp3");
            dir.fs.create_dir_all(dir.path("trash")).unwrap();
            assert_eq!(dir.fs.exists(dir.path("in/x.mp3")), ignores_case);

            if !ignores_case {
                dir.fs
                    .hard_link(dir.path("in/x.MP3"), dir.path("in/x.mp3"))
                    .unwrap();
            }

            run_all(Config {
                force,
                to_dir: None,
                trash_source: true,
                trash: dir.path("trash"),
                ..dir.config()
            });

            assert_eq!(dir.read("in/x.mp3"), "new");

            if ignores_case {
                assert_eq!(dir.list("in"), ["x.MP3"]);
                assert!(dir.list("trash").is_empty());
            } else {
                assert_eq!(dir.list("in"), ["x.mp3"]);
                assert_eq!(dir.list("trash"), ["x.MP3"]);
            }
        }
    }

    #[test]
    fn part_ext_is_checked() {
        let parse = |ext| Audiovert::try_parse_from(["audiovert", "--part-ext", ext]);

        assert_eq!(parse("tmp").ok().unwrap().part_ext, "tmp");

        for ext in ["", "a/b", "a\\b"] {
            assert!(parse(ext).is_err(), "{ext:?}");
        }
    }

    /// Runs with everything in `in`, returning the error and the diagnostics.
    fn run_diagnosed(config: &Config) -> (Option<String>, Vec<(Severity, String, String)>) {
        let recorder = Recorder::new();
        let result = run(&recorder, config);
        let described = recorder.end();

        let diagnostics = described
            .diagnostics()
            .iter()
            .map(|d| {
                let file = d.file().unwrap_or_default().to_owned();
                (d.severity(), file, d.message().to_owned())
            })
            .collect();

        (result.err().map(|e| e.to_string()), diagnostics)
    }

    /// Checks that `path` is an error, which only `--keep-going` skips. Before
    /// each run `prepare` is called.
    fn assert_unreadable(dir: &Dir, path: &Path, message: &str, prepare: impl Fn()) {
        prepare();
        let (error, diagnostics) = run_diagnosed(&dir.config());
        assert_eq!(error.as_deref(), Some("Aborting due to 1 errors"));

        let [(Severity::Error, file, actual)] = &diagnostics[..] else {
            panic!("{diagnostics:?}");
        };

        assert_eq!(Path::new(file), path);
        assert!(actual.starts_with(message), "{actual}");
        assert_eq!(dir.read("out/x.mp3"), "old");

        let config = Config {
            keep_going: true,
            ..dir.config()
        };

        prepare();
        let (error, diagnostics) = run_diagnosed(&config);
        assert_eq!(error, None);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(dir.read("out/x.mp3"), "new");
    }

    #[test]
    fn broken_archive_is_an_error_for_that_archive() {
        for name in ["in/a.zip", "in/a.7z"] {
            let dir = Dir::new("in/x.mp3", "out/x.mp3");
            dir.fs.write(dir.path(name), "not an archive").unwrap();
            assert_unreadable(&dir, &dir.path(name), "Cannot read archive: ", || {});
        }
    }

    /// The unrar library opens the path itself, so the archive also has to be on
    /// the real disk.
    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "the unrar library only reads from the real disk"
    )]
    fn broken_rar_archive_is_an_error_for_that_archive() {
        let path = env::temp_dir().join(format!("audiovert-test-{}.rar", process::id()));

        let mut dir = Dir::new("in/x.mp3", "out/x.mp3");
        dir.memory.put(&path, b"not an archive").unwrap();
        dir.paths.push(path.clone());

        fs::write(&path, "not an archive").unwrap();
        assert_unreadable(&dir, &path, "Cannot read archive: ", || {});
        fs::remove_file(&path).unwrap();
    }

    /// A zip archive with an empty entry of each name.
    fn zip(names: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut directory = Vec::new();

        for name in names {
            let offset = out.len() as u32;
            let len = name.len() as u16;

            out.extend(b"PK\x03\x04\x0a\0");
            out.extend([0; 20]);
            out.extend(len.to_le_bytes());
            out.extend([0; 2]);
            out.extend(name.as_bytes());

            directory.extend(b"PK\x01\x02\x0a\0\x0a\0");
            directory.extend([0; 20]);
            directory.extend(len.to_le_bytes());
            directory.extend([0; 12]);
            directory.extend(offset.to_le_bytes());
            directory.extend(name.as_bytes());
        }

        let offset = out.len() as u32;
        let count = names.len() as u16;

        out.extend(&directory);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend(count.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend((directory.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        out.extend([0; 2]);
        out
    }

    #[test]
    fn unsafe_entry_names_are_warned_about() {
        let dir = Dir::new("in/x.mp3", "out/x.mp3");
        dir.fs
            .write(dir.path("in/a.zip"), zip(&["../b.mp3", "c.mp3"]))
            .unwrap();

        let (error, diagnostics) = run_diagnosed(&dir.config());
        assert_eq!(error, None);

        let [(Severity::Warning, file, message)] = &diagnostics[..] else {
            panic!("{diagnostics:?}");
        };

        assert_eq!(Path::new(file), dir.path("in/a.zip"));
        assert_eq!(message, "Skipped unsafe entry name ../b.mp3");
        assert_eq!(dir.list("out/a"), ["c.mp3"]);
    }

    #[test]
    fn missing_path_is_an_error_for_that_path() {
        let dir = Dir::new("in/x.mp3", "out/x.mp3");

        let config = Config {
            paths: vec![dir.path("missing"), dir.path("in")],
            keep_going: true,
            ..dir.config()
        };

        let (error, diagnostics) = run_diagnosed(&config);
        assert_eq!(error, None);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(Path::new(&diagnostics[0].1), dir.path("missing"));
        assert_eq!(dir.read("out/x.mp3"), "new");
    }

    #[test]
    fn unreadable_directory_is_an_error_for_that_directory() {
        let dir = Dir::new("in/x.mp3", "out/x.mp3");
        let locked = dir.path("in/locked");
        dir.fs.create_dir_all(&locked).unwrap();

        // Permissions are not enforced in memory. The directory it is in is
        // read first.
        assert_unreadable(&dir, &locked, "Cannot read: permission denied", || {
            _ = dir.memory.fail_reads(1, 1, io::ErrorKind::PermissionDenied);
        });
    }

    #[test]
    fn symlinks_which_are_not_followed_are_warned_about() {
        let dir = Dir::new("in/x.mp3", "out/x.mp3");
        dir.fs.symlink(dir.path("out"), dir.path("in/dir")).unwrap();
        dir.fs
            .symlink("missing.mp3", dir.path("in/dangling.mp3"))
            .unwrap();

        let (error, mut diagnostics) = run_diagnosed(&dir.config());
        diagnostics.sort_by(|a, b| a.1.cmp(&b.1));

        assert_eq!(error, None);
        assert_eq!(diagnostics.len(), 2);
        assert!(diagnostics.iter().all(|d| d.0 == Severity::Warning));
        assert_eq!(Path::new(&diagnostics[0].1), dir.path("in/dangling.mp3"));
        assert_eq!(Path::new(&diagnostics[1].1), dir.path("in/dir"));
    }

    /// Runs with ffmpeg replaced, returning the notes.
    fn run_noted(mut config: Config) -> Vec<String> {
        config.run_command = |fs, command, _| write_output(fs, command, ExitStatus::default());

        let recorder = Recorder::new();
        run(&recorder, &config).unwrap();
        let described = recorder.end();
        described.notes().into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn output_below_the_input_is_left_out() {
        for (to_dir, force) in [("in/out", false), ("in/out", true), ("in/../in/out", false)] {
            let dir = Dir::new("in/x.flac", "in/y.mp3");

            let config = || Config {
                force,
                to_dir: Some(dir.path(to_dir)),
                ..dir.config()
            };

            // There is nothing to leave out yet.
            assert!(run_noted(config()).is_empty());

            for _ in 0..2 {
                // Overlapping paths don't repeat it.
                let notes = run_noted(Config {
                    paths: vec![dir.path("in"), dir.path("in/../in")],
                    ..config()
                });

                assert_eq!(notes.len(), 1, "{notes:?}");
                assert!(notes[0].contains("the output directory"), "{notes:?}");
                assert_eq!(dir.list("in"), ["out", "x.flac", "y.mp3"]);
                assert_eq!(dir.list("in/out"), ["x.mp3", "y.mp3"]);
            }
        }
    }

    #[test]
    fn trash_below_the_input_is_left_out() {
        let dir = Dir::new("in/x.flac", "out/y.mp3");
        dir.fs.create_dir_all(dir.path("in/a/trash")).unwrap();
        dir.fs
            .write(dir.path("in/a/trash/old.flac"), "old")
            .unwrap();

        for trash_source in [false, true, true] {
            let notes = run_noted(Config {
                trash: dir.path("in/a/trash"),
                trash_source,
                ..dir.config()
            });

            assert_eq!(notes.len(), 1, "{notes:?}");
            assert!(notes[0].contains("the trash directory"), "{notes:?}");
        }

        assert_eq!(dir.list("out"), ["x.mp3", "y.mp3"]);
        assert_eq!(dir.list("in/a/trash"), ["old.flac", "x.flac"]);
    }

    #[test]
    fn output_given_as_a_path_is_searched() {
        for given in ["in/out", "in/out/b"] {
            let dir = Dir::new("in/x.mp3", "in/y.mp3");
            dir.fs.create_dir_all(dir.path("in/out/b")).unwrap();
            dir.fs.write(dir.path("in/out/b/z.mp3"), "z").unwrap();

            let notes = run_noted(Config {
                paths: vec![dir.path("in"), dir.path(given)],
                to_dir: Some(dir.path("in/out")),
                ..dir.config()
            });

            assert!(notes.is_empty(), "{notes:?}");
            assert_eq!(dir.list("in/out"), ["b", "out", "x.mp3", "y.mp3"]);
            assert_eq!(dir.read("in/out/out/b/z.mp3"), "z");
        }
    }

    #[test]
    fn run_in_place_finds_its_files() {
        let dir = Dir::new("in/x.flac", "in/y.mp3");

        for to_dir in [None, Some(dir.path("in")), Some(dir.path("in/../in"))] {
            let notes = run_noted(Config {
                to_dir,
                ..dir.config()
            });

            assert!(notes.is_empty(), "{notes:?}");
            assert_eq!(dir.list("in"), ["x.flac", "x.mp3", "y.mp3"]);
            dir.fs.remove_file(dir.path("in/x.mp3")).unwrap();
        }
    }

    #[test]
    fn output_is_left_out_unread_and_through_symlinks() {
        let dir = Dir::new("in/x.mp3", "out/x.mp3");
        dir.fs.create_dir_all(dir.path("in/sorted/a")).unwrap();
        dir.fs
            .symlink(dir.path("in/sorted"), dir.path("link"))
            .unwrap();

        // Only the searched directory can be read.
        let kind = io::ErrorKind::PermissionDenied;
        _ = dir.memory.fail_reads(1, usize::MAX, kind);

        let (error, diagnostics) = run_diagnosed(&Config {
            to_dir: Some(dir.path("link")),
            ..dir.config()
        });

        assert!(!dir.memory.fail_reads(0, 0, kind));
        assert_eq!(error, None);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(dir.list("in/sorted"), ["a", "x.mp3"]);
    }
}
