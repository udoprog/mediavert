# Converting audio (`mediavert audio`)

**What you'll do:** batch-convert lossless music libraries, process zipped or
rared albums in memory, and organize tracks into a clean directory structure
built from embedded tags.

`mediavert audio` (also available as the standalone `audiovert` binary)
recursively scans directories and archives (`.zip`, `.rar`, `.7z`) for audio
files (`flac`, `wav`, `mp3`, `ogg`, `aac`) while skipping hidden files and
matching extensions case-insensitively.

## Quick start

Always preview a run first with `--dry-run` / `-D` (which also enables verbose
output):

```sh
mediavert audio --dry-run --to sorted unsorted
```

By default:

* **Lossless** files (`flac`, `wav`) are converted via `ffmpeg` to `mp3` at
  `320kbps`.
* **Lossy** files (`mp3`, `ogg`, `aac`) are hard-linked into the destination
  directory (or copied when read from an archive, or moved with `--move`).
* Existing destination files are left untouched unless `--force` / `-f` is set.
* Two inputs that would write to the same destination path are caught as a
  collision error before work starts.

Once the plan looks right, remove `--dry-run`:

```sh
mediavert audio --to sorted unsorted
```

## Organizing by tags with `--meta`

Pass `--meta` to build destination paths from embedded audio tags instead of
mirroring the input folder layout:

```text
{Artist}/{Album} ({Year})/[{Media} {Disc:02}/]{Artist} - {Album} - {Track:02} - {Title}.{ext}
```

The disc subdirectory is included automatically when an album has more than one
disc. Try it on the bundled example (which intentionally includes a duplicate
album across a directory and an archive, so `-k` / `--keep-going` reports the
collision and processes the rest):

```sh
mediavert audio --meta -D -k examples/unsorted --to examples/sorted
```

A track missing any required tag (year, album, artist, title, or track number)
is reported as an error and skipped. Use `--meta-dump` or `--meta-dump-error`
to inspect tags, and `--meta-internal` to write tags with the built-in `lofty`
writer instead of `ffmpeg`'s `-map_metadata`.

## Reading archives in memory

When `mediavert audio` encounters `.zip`, `.rar`, or `.7z` archives, it reads
them in memory and treats them just like directories named after the archive—no
temporary extraction folder required:

```text
input/
  # music.zip (archive)
  music/
    song1.flac
    song2.flac
```

## Custom conversion rules and bitrates

Override the default `lossless=mp3`, `lossy=same` rules with `-c` /
`--conversion`:

```sh
# Convert everything to 192kbps Ogg Vorbis
mediavert audio -c ogg --bitrates ogg=192 --to sorted unsorted

# Convert FLAC to both MP3 and Ogg in one pass
mediavert audio -c flac=mp3 -c flac=ogg --to sorted unsorted

# Keep every file in its original format, just reorganize by tags
mediavert audio --meta -c same --to sorted unsorted
```

Supported selectors are `lossless`, `lossy`, or a specific format (`flac`,
`wav`, `mp3`, `ogg`, `aac`), paired with a target format or `same`. Default
bitrates are `320kbps` for `mp3` and `192kbps` for `ogg` and `aac`. Pass
`--force-bitrates` to re-encode formats listed in `--bitrates` even when the
source is already in that format.

## Atomic writes and safe trashing

* **Atomic output**: conversions write to a `<target>.part` file (configurable
  with `--part-ext`) and rename it into place only after `ffmpeg` and tagging
  succeed. Leftover `.part` files from interrupted runs are cleaned up
  automatically.
* **Non-destructive cleanup**: pass `--trash-source` / `-r` to move source
  files to a trash directory (`--trash`, defaulting to `~/trash` or `~/Trash`)
  only after every task reading that source succeeds. Files in the trash are
  never overwritten (clashes become `name (1).ext`), and directories emptied by
  trashing are removed automatically. Archive entries and files transferred
  with `--move` are never trashed.
