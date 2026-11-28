# The mediavert manual

**mediavert** turns messy folders and archives of comics, manga, and music into
clean, consistent, ready-to-enjoy libraries in a single pass.

It bundles two specialized batch-conversion tools under one CLI (also available
as standalone binaries):

* `mediavert books` ([`bookvert`](books.md)): scans directories and `.zip`,
  `.cbz`, `.rar`, `.cbr`, `.7z`, and `.cb7` archives for images, groups them
  into volumes, resolves duplicates interactively or by policy, and writes
  `.cbz` books with optional `ComicInfo.xml` metadata.
* `mediavert audio` ([`audiovert`](audio.md)): recursively converts lossless
  music to your target format, reads `.zip`, `.rar`, and `.7z` archives in
  memory, organizes tracks by embedded tags, and keeps your source files safe
  with dry runs, atomic writes, and non-destructive trashing.

## Getting started

1. [Installing mediavert](installing.md): install prebuilt binaries with the
   install script, a package, or from source with Cargo.

## Guides

2. [Converting books (`mediavert books`)](books.md): package image folders and
   archives into `.cbz` volumes with interactive TUI selection, `--pick`
   policies, and `ComicInfo.xml` metadata.
3. [Converting audio (`mediavert audio`)](audio.md): transcode lossless audio,
   process archives without unpacking, and organize music libraries by tags.
