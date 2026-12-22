# Converting books (`mediavert books`)

**What you'll do:** package loose folders and archives of comic or manga page
images into consistently numbered `.cbz` comic-book archives with
`ComicInfo.xml` reader metadata.

Comic and manga downloads often arrive as a mix of directories and compressed
archives, sometimes with duplicate or corrected releases for the same chapter.
`mediavert books` (also available as the standalone `bookvert` binary) scans
those inputs, groups pages by volume number, lets you choose which copy to keep
when duplicates exist, and writes `.cbz` files ready for comic readers. It has
no external runtime dependencies.

Supported inputs:

* **Archives:** `.zip`, `.cbz`, `.rar`, `.cbr`, `.7z`, and `.cb7` (read in
  memory without unpacking to disk).
* **Images:** `jpg`/`jpeg`, `png`, `gif`, `bmp`, `webp`, `avif`, and
  `tif`/`tiff`.

Without a path, the current directory is scanned. Hidden files are skipped.

## Quick start

Suppose you have a series folder where Chapter 1 has both an original release
and a fixed release:

* `That time I sorted books/Chapter 1/`
* `That time I sorted books/Chapter 1 fix/`
* `That time I sorted books/Chapter 2/`

Start with a `--dry-run` on the bundled example. This lets you step through the
interactive picker and see what would be created without writing any files:

```sh
mediavert books --dry-run --out /tmp/out "examples/That time I sorted books"
```

## How volumes are numbered

Each folder (or archive holding a single folder, or images at the archive root)
is assigned a volume number from its name. When an archive contains several
folders, each folder is numbered from its own name.

`mediavert books` looks for the number after the first volume or chapter
keyword (`vol`, `volume`, `v`, `ch`, `chapter`, or `#`, such as `Vol 5`, `v2`,
or `#3`). If none of those keywords appear, it falls back to the last number in
the name. Whenever a name contains more than one number, it prints a warning
showing which volume number it picked; entries with no number are skipped with
a warning.

## Interactive terminal picker

By default (unless `--non-interactive` / `-n` is passed), `mediavert books`
opens an interactive terminal interface before writing anything. There you can
review every detected volume, set or edit the series name, and—when two or more
sources share the same volume number—compare page counts and file sizes to pick
which copy to keep:

![Volumes overview](../doc/showcase.png)

![Selecting a book](../doc/showcase2.png)

Once you set the output name (or pass `--name "That time I sorted books"`) and
confirm your selections, `mediavert books` writes:

* `That time I sorted books 001.cbz`
* `That time I sorted books 002.cbz`

Inside each `.cbz`, pages are sorted by filename, with numbers compared by
value so that `2.jpg` comes before `10.jpg`, and stored uncompressed (`p0.jpg`,
`p1.jpg`, ... zero-padded to fit the page count) alongside `ComicInfo.xml`. Use
`--volume-digits <n>` to control volume zero-padding (default `3`, or `0` to
match the widest volume number).

## Scripted selection with `--pick`

For unattended runs or scripts, pass `--pick` / `-p` to choose among duplicate
releases automatically, together with `--non-interactive` / `-n` to skip the
terminal picker and stop with an error if the series name is missing or any
volume still has an unresolved choice.

Each rule has the form `[from=]to`, with multiple rules separated by commas.
Rules that specify a `from` selector are checked before catch-all rules:

* **`from`** (which volumes or candidates the rule applies to): a volume number
  (`3`), a range (`n..m` exclusive, `n..=m` inclusive, `n..`, `..m`, `..=m`, or
  `..`), or a `/regex/` matching candidate names.
* **`to`** (which candidate to pick): `first`, `last`, `most-pages`, `largest`,
  `smallest`, a zero-based index (`0`, `1`, ...), or a regular expression
  matching the first candidate name (wrap in `/regex/` if it contains `,` or
  `=`).

The name of a candidate, which is also what the picker shows, depends on where
its pages are:

* **A folder below the given path:** the folder relative to that path, such as
  `raw/Chapter 1`.
* **A folder given directly:** the folder's own name, such as `Chapter 1 fix`.
  This is also so for `.`, which has the name of the current directory.
* **The root of an archive:** the archive's name without its extension, such as
  `Chapter 1 fix`.
* **A folder inside of an archive:** the archive's name followed by the folder,
  such as `Chapter 1 fix/pages`.

Examples:

```sh
# Always pick the release with the most pages
mediavert books -n -p most-pages --name "My Series" --out out/ raw/

# Prefer releases containing "fix", otherwise pick the largest file
mediavert books -n -p "/fix/=last,largest" --name "My Series" --out out/ raw/

# Combine per-volume rules with ranges and a fallback
mediavert books -n -p "3=1,1..=5=most-pages,first" --name "My Series" --out out/ raw/
```

## Filtering volumes

Limit which volumes are converted with `--include` / `-i` and `--exclude` /
`-e`. Each accepts a single volume number, a range (`1..10`, `..=10`, `..`), a
`/regex/` matching the same names as `--pick`, or `full` to match
every volume. Anything else is taken as a regular expression too, so `-i fix` is
the same as `-i /fix/`:

```sh
mediavert books --include 1..=10 --exclude /draft/ --out out/ raw/
```

## Embedding `ComicInfo.xml` metadata

Every generated `.cbz` includes a `ComicInfo.xml` metadata file (used by comic
library managers such as Komga, Kavita, and Calibre) with the title, series
name, volume number, and page count. You can fill in additional fields with
command-line flags:

```sh
mediavert books \
  --name "My Manga" \
  --series "My Manga" \
  --author "Jane Doe" \
  --artist "John Smith" \
  --publisher "Example Press" \
  --genre "Adventure,Fantasy" \
  --language en \
  --manga YesAndRightToLeft \
  --out out/ raw/
```

Available metadata flags: `--series`, `--author` (alias `--writer`), `--artist`
(alias `--penciller`), `--publisher`, `--genre`, `--language` (ISO language
code such as `en` or `ja`), `--manga` (`Yes`, `No`, or `YesAndRightToLeft`),
and `--summary`.

## Safe archive and file handling

* **In-memory archive reading:** `.zip`, `.cbz`, `.rar`, `.cbr`, `.7z`, and
  `.cb7` archives are read directly without extracting them to a temporary
  folder.
* **Path safety:** archive entries with unsafe paths (absolute paths, drive
  prefixes, or `..` traversal) are skipped with a warning.
* **Safe writes:** each `.cbz` is written to a temporary `.part` file first and
  renamed into place only when complete. Existing output files are never
  overwritten unless `--force` / `-f` is passed.

## Running it again

New chapters can be added by running the same command again, also when the
output ends up among the inputs. A line says what was left out:

* **Output below a scanned folder**, as with `--out out .`: the output folder is
  not scanned, unless it or a folder inside of it is given as a path too. This
  only goes for a folder given with `--out`. Without it the output is written to
  the current directory, which is still scanned by `mediavert books ..`, since it
  may well hold a book.
* **Output in a scanned folder**, as with `mediavert books .`: a `.cbz` which
  this run would write is not used as a source if its volume has another one. If
  it is all there is of its volume, that volume is done. The file is then left
  as it is, also with `--force`.

Which files those are depends on the name and on `--volume-digits`. If the name
is only given in the picker, the `.cbz` files from an earlier run are shown there
as copies of their volumes. Picking one of them leaves it as it is.

## Inputs which can't be read

A broken archive or a directory which can't be read is reported, and the other
volumes are still written. The run then ends with an error saying how many
inputs could not be read, so that a script can tell that something is missing.
This is also so after using the interactive picker. A folder with a page which
can't be read is left out as a whole, instead of writing an incomplete volume.

Symlinks to pages and archives are followed. If the file is also found directly
it is only used there, with a warning if that leaves a page out of the folder
with the symlink. Symlinks to directories are skipped with a warning, unless
they are given as a path themselves. Pages and folders whose names are not
UTF-8 are skipped with a warning too.

## Output

While it runs, `mediavert books` shows what it is doing on stderr: scanning the
inputs, grouping them into volumes, picking, and a line for each `.cbz` it
writes (or would write, with `--dry-run`) with its page count, size and source.
Warnings about input names, such as a name with several numbers or an unsafe
archive entry, say which folder or archive they are about.

The paths of the written `.cbz` files are printed on stdout, one per line, so
they can be piped to another program.

* `--verbose` / `-v` also shows the `ComicInfo.xml` of each volume.
* `--quiet` / `-q` only shows what went wrong, and the written paths.
* `--plain` prints only lines which stay, without redrawing what is running.
  This is what happens anyway when stderr is not a terminal.
* `--color <WHEN>` picks when to use colour: `auto`, `always`, or `never`.
