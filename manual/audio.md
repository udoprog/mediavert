# Converting audio (`mediavert audio`)

**What you'll do:** convert lossless music into portable formats, read zipped
or rared albums directly in memory, and optionally sort tracks into folders
built from their embedded tags.

Music downloads often mix bulky lossless albums (`flac`, `wav`), compressed
tracks (`mp3`, `ogg`, `aac`), and compressed archives in inconsistent folder
layouts. `mediavert audio` (also available as the standalone `audiovert`
binary) scans those folders and archives recursively, converts lossless audio
with `ffmpeg`, links or copies tracks that already match the target format, and
can organize the result by audio tags.

Hidden files are skipped, `.gitignore` and `.ignore` files are not applied, and
extensions (`flac`, `wav`, `mp3`, `ogg`, `aac`, plus `.zip`, `.rar`, and `.7z`
archives) are matched case-insensitively. Without a path, the current directory
is scanned.

## Quick start

Preview a run first with `--dry-run` / `-D` to see every planned task without
changing any files (a dry run also turns on verbose output):

```sh
mediavert audio --dry-run --to sorted unsorted
```

With the default rules:

* **Lossless** files (`flac`, `wav`) are converted via `ffmpeg` to `mp3` at
  `320 kbps`.
* **Lossy** files (`mp3`, `ogg`, `aac`) are hard-linked into the destination
  directory so they do not duplicate disk space (files read from archives are
  copied, and `--move` moves regular files instead of linking). If the
  destination is on another filesystem, such as a USB stick or a NAS, or on one
  without hard links, such as exFAT, they are copied instead. With `--move` to
  another filesystem, the source is removed once the copy is complete.
* **Symlinks** to lossy files are followed, so the destination gets the file
  itself. `--move` then removes only the symlink, and leaves the file it points
  at where it is. Symlinks to directories, and those which lead nowhere, are
  skipped with a warning.
* **Destination:** `--to <dir>` writes into a separate output directory.
  Without `--to`, conversions happen in place inside the searched folder.
* **Running it again:** an output directory below a searched folder, as with
  `--to out .`, is left out of the search, so what is already converted is not
  picked up as a source. So is the trash folder, even without `--trash-source`,
  since what is in it was thrown away. A line says which folder was left out.
  To search one anyway, give it or a folder inside of it as a path. If `--to`
  is the searched folder itself, nothing is left out.
* **Safety checks:** existing destination files are skipped unless `--force` /
  `-f` is set. If two inputs would write to the same destination path,
  `mediavert audio` reports a collision error and aborts before starting work
  (unless `--keep-going` / `-k` is passed).
* **Unreadable inputs:** a directory which can't be read, or a broken archive,
  is reported as an error, which aborts the run before anything is written. Pass
  `--keep-going` / `-k` to skip it and go on with the rest.

Once the plan looks right, remove `--dry-run`:

```sh
mediavert audio --to sorted unsorted
```

A file which is both moved and converted, as with `--move -c same -c flac=mp3`,
is moved last. If the conversion fails it stays where it is, so that running the
same command again can finish the job.

## Reading archives in memory

When `mediavert audio` encounters `.zip`, `.rar`, or `.7z` archives, it reads
them in memory and treats each archive like a folder named after it—no
temporary extraction directory needed:

```text
input/
  # music.zip (archive)
  music/
    song1.flac
    song2.flac
```

Archive entries with unsafe paths (absolute paths, drive prefixes, or `..`
traversal) are skipped with a warning.

## Organizing by tags with `--meta`

By default, output paths mirror the input folder layout. Pass `--meta` to build
destination paths from embedded audio tags instead:

```text
{Artist}/{Album} ({Year})/[{Media} {Disc:02}/]{Artist} - {Album} - {Track:02} - {Title}.{ext}
```

The disc subfolder is added automatically when the tags report more than one
disc (prefixed with the media type, such as `CD` or `12 Vinyl`, when present).
Without `--to`, the tag-based folders are created inside the searched
directory.

Try it on the bundled example. It intentionally includes one album both as a
folder and inside a `.7z` archive, so `-k` / `--keep-going` reports the
collision and previews the rest:

```sh
mediavert audio --meta -D -k examples/unsorted --to examples/sorted
```

A track missing any required tag (year, album, artist, title, or track number)
is reported as an error, which aborts the run before anything is written. Pass
`--keep-going` / `-k` to skip such tracks and go on with the rest. What the main
kind of tag of a format lacks, such as ID3v2 in `mp3` and `wav`, is taken from
any other tags in the file, such as APE, ID3v1 or RIFF INFO. Use
`--meta-dump` to print tags for processed files, or `--meta-dump-error` to print
tags only for files with metadata errors. By default `ffmpeg` copies tags with
`-map_metadata`; pass `--meta-internal` to write tags with the built-in `lofty`
tagger instead. Covers are kept in `mp3`, `flac` and `ogg` files either way, but
in `aac` files only with `--meta-internal`. The built-in tagger does not keep a
performer, license, script or R128 gain in `mp3`, `aac` and `wav` files, since
ID3v2 has no key for them.

## Custom conversion rules and bitrates

Pass `-c` / `--conversion` to override the default `lossless=mp3` and
`lossy=same` rules. Because specifying `-c` replaces the defaults, include
`-c lossy=same` if you also want unchanged lossy files transferred.

```sh
# Convert lossless files to 256 kbps Ogg Vorbis and keep existing lossy files
mediavert audio -c lossless=ogg -c lossy=same --bitrates ogg=256 --to sorted unsorted

# Convert every supported audio file to 192 kbps Ogg Vorbis
mediavert audio -c ogg --bitrates ogg=192 --to sorted unsorted

# Convert FLAC to both MP3 and Ogg in one run
mediavert audio -c flac=mp3 -c flac=ogg --to sorted unsorted

# Keep every file in its original format, just reorganize by tags
mediavert audio --meta -c same --to sorted unsorted
```

Each rule has the form `from=to`, a bare target format (converts every
supported audio file to that format), or bare `same` (keeps every file as-is).
Supported `from` selectors are `lossless`, `lossy`, or a specific format
(`flac`, `wav`, `mp3`, `ogg`, `aac`), paired with a target format or `same`.

Default bitrates are `320 kbps` for `mp3` and `192 kbps` for `ogg` and `aac`
(set `<format>=0` to use the default). Pass `--force-bitrates` to re-encode
formats listed in `--bitrates` even when the source is already in that format.

## Safe writes and non-destructive cleanup

* **Temporary `.part` files:** conversions, links and copies are made as
  `<target>.part` (customizable with `--part-ext`) and renamed into place only
  once they are complete, for a conversion after `ffmpeg` and tagging succeed.
  With `--force`, an existing file is replaced by that rename, so it is left as
  it was if anything fails. Leftover `.part` files from interrupted runs
  are cleaned up automatically on the next run.
* **Trash instead of delete:** source files are never deleted. Pass
  `--trash-source` / `-r` to move source files to a trash folder (`--trash`,
  defaulting to `~/trash`, or `~/Trash` if it exists) only after every task
  reading that source succeeds. Existing files in the trash are never
  overwritten (conflicts become `name (1).ext`), and folders below a searched
  path left empty by trashing are removed automatically. The trash folder must
  be on the same filesystem as the sources. Files inside archives and files
  moved with `--move` are never trashed.
* **Files already in place:** a source which is its own destination, such as
  with `-c same` in place or `--to` naming the searched folder, is left as it
  is. It is neither replaced by `--force` nor trashed.

## Output

While it runs, `mediavert audio` shows what it is doing on stderr: scanning the
inputs, then a line for each file it converts, links, copies or moves (or
would, with `--dry-run`) with the source it came from, and a line for each
source it moves to the trash. Unsupported files and files which cannot be
planned, such as a collision or a track missing tags with `--meta`, are
reported with the file they are about. A failed `ffmpeg` run shows the command
and what it printed.

The paths of the written files are printed on stdout, one per line, so they
can be piped to another program. `--meta-dump` prints its tags on stdout too.

* `--verbose` / `-v` also shows every step, the `ffmpeg` commands, and the
  destinations which already exist. `--dry-run` turns it on.
* `--quiet` / `-q` only shows what went wrong, and the written paths.
* `--plain` prints only lines which stay, without redrawing what is running.
  This is what happens anyway when stderr is not a terminal.
* `--color <WHEN>` picks when to use colour: `auto`, `always`, or `never`.
