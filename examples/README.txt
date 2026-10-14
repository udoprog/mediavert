# Examples

The following folder contains example data for mediavert.

## Music

The music is [Ghosts I-IV], by [Nine Inch Nails], which is released under
[`BY-NC-SA`].

It has been re-encoded to 32kbps because the purpose of this is to demonstrate
the sorting capabilities, not to distribute music. While mp3 is an excellent
format even at these bitrates I apologise to the artist.

[Ghosts I-IV]: https://www.nin.com/music/ghosts/
[Nine Inch Nails]: https://www.nin.com/
[`BY-NC-SA`]: https://creativecommons.org/licenses/by-nc-sa/3.0/us/

## Books

`That time I sorted books` holds one page per book in plain directories.

`archives` holds zip input for bookvert's archive loading. `Chapter 5.zip`
has a single book with its pages at the zip root (numbered by the archive
name), and `Chapters.zip` has two books in separate directories (numbered by
directory name). The pages are the same empty placeholder images. Since the
books have no common name, pass one:

    mediavert books --non-interactive --dry-run --name Example --out <out> examples/archives
