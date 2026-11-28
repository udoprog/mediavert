# Converting books (`mediavert books`)

**What you'll do:** turn loose folders and mixed archives of comic or manga
pages into cleanly numbered `.cbz` volumes with optional `ComicInfo.xml`
metadata.

`mediavert books` (also available as the standalone `bookvert` binary) scans
directories and archives (`.zip`, `.cbz`, `.rar`, `.cbr`, `.7z`, and `.cb7`)
for image files (`jpg`/`jpeg`, `png`, `gif`, `bmp`, `webp`, `avif`,
`tif`/`tiff`), groups them by volume, and builds `.cbz` files.

## Quick start

Suppose you have a semi-structured series folder where one chapter has a
duplicate fix release:

* `That time I sorted books/Chapter 1/`
* `That time I sorted books/Chapter 1 fix/`
* `That time I sorted books/Chapter 2/`

Run a dry run against the bundled example:

```sh
mediavert books --dry-run --out /tmp/out "examples/That time I sorted books"
```

Each folder (or archive) is assigned a volume number from its name: the number
after the first volume or chapter keyword (`vol`, `volume`, `v`, `ch`,
`chapter`, or `#`, such as `Vol 5`, `v2`, or `#3`), falling back to the last
number in the name. Whenever a name contains more than one number, `bookvert`
prints a warning naming the number it picked.

## Interactive TUI

When two or more sources map to the same volume number, `mediavert books` opens
an interactive terminal UI so you can inspect page counts and sizes and choose
which source to keep:

![Volumes overview](../doc/showcase.png)

![Selecting a book](../doc/showcase2.png)

Once you set the output name (or pass `--name "That time I sorted books"`) and
confirm your selections, `mediavert books` writes:

* `That time I sorted books 001.cbz`
* `That time I sorted books 002.cbz`

Use `--volume-digits <n>` to control zero-padding (default `3`, or `0` to fit
the widest volume number).

## Scripted selection with `--pick`

For unattended runs or repeatable scripts, pass `--pick` / `-p` (and
`--non-interactive` / `-n` to fail instead of prompting if a choice remains
unresolved).

Format: `[from=]to`, with multiple predicates separated by commas. Predicates
with a `from` selector are evaluated before catch-all predicates.

* **`from`**: a volume number (`3`), a range (`n..m`, `n..=m`, `n..`, `..m`,
  `..=m`, or `..`), or a `/regex/` matching book titles.
* **`to`**: `first`, `last`, `most-pages`, `largest`, `smallest`, a zero-based
  index (`0`, `1`, ...), or a regular expression matching the first book title
  (wrap in `/regex/` if it contains `,` or `=`).

Examples:

```sh
# Always pick the version with the most pages
mediavert books -n -p most-pages --name "My Series" --out out/ raw/

# Prefer releases containing "fix", otherwise pick the largest file
mediavert books -n -p "/fix/=last,largest" --name "My Series" --out out/ raw/

# Mix per-volume rules with ranges
mediavert books -n -p "3=1,1..=5=most-pages,first" --out out/ raw/
```

## Filtering volumes

Narrow down which volumes are converted with `--include` / `-i` and
`--exclude` / `-e`. Each accepts a single volume number, a range (`1..10`,
`..=10`, `..`), a `/regex/`, or `full`:

```sh
mediavert books --include 1..=10 --exclude /draft/ --out out/ raw/
```

## Embedding `ComicInfo.xml` metadata

`mediavert books` can generate and embed `ComicInfo.xml` inside each output
`.cbz` so comic readers and library managers (like Komga, Kavita, or Calibre)
pick up series metadata automatically:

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
(alias `--penciller`), `--publisher`, `--genre`, `--language`, `--manga`
(`Yes`, `No`, or `YesAndRightToLeft`), and `--summary`.

## Safe archive handling

Archives (`.zip`, `.cbz`, `.rar`, `.cbr`, `.7z`, `.cb7`) are read directly
without needing to extract them to disk first. Entries with unsafe paths
(absolute paths, drive prefixes, or `..` traversal) are skipped with a warning.
Existing output files are never overwritten unless `--force` / `-f` is given.
