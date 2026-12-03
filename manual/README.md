# The mediavert manual

Downloaded comics, manga, and music often arrive as a mix of loose folders and
compressed archives (`.zip`, `.rar`, `.7z`) with inconsistent names or bulky
lossless audio files. **mediavert** is a command-line tool that converts and
organizes them into the formats and folder layouts readers and music players
expect.

It bundles two subcommands under one CLI, each also installed as a standalone
binary:

* `mediavert books` ([`bookvert`](books.md)): scans folders and archives for
  comic or manga page images, groups them into numbered volumes, and packages
  them into `.cbz` comic-book archives with `ComicInfo.xml` reader metadata.
  When more than one folder or archive matches the same volume, you can choose
  which copy to keep in an interactive terminal picker or automate the choice
  with `--pick` rules.
* `mediavert audio` ([`audiovert`](audio.md)): scans folders and archives for
  audio files, converts lossless tracks (`flac`, `wav`) with `ffmpeg`, links or
  copies tracks that are already in the target format, and can sort the output
  into folders built from embedded audio tags.

Both subcommands read archives directly in memory without unpacking them to
temporary folders, support `--dry-run` to preview changes first, write outputs
through temporary `.part` files, and leave existing destination files untouched
unless `--force` is passed.

## Getting started

1. [Installing mediavert](installing.md): install prebuilt binaries with the
   install script, download a release archive or Linux package, or build from
   source with Cargo.

## Guides

2. [Converting books (`mediavert books`)](books.md): package image folders and
   archives into numbered `.cbz` volumes, pick between duplicates interactively
   or with `--pick` rules, and add `ComicInfo.xml` metadata.
3. [Converting audio (`mediavert audio`)](audio.md): convert lossless music,
   read archives without unpacking, organize tracks by embedded tags, and move
   converted sources to a trash folder.
