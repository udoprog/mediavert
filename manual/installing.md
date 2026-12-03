# Installing mediavert

**What you'll do:** install `mediavert` (along with the standalone `bookvert`
and `audiovert` binaries) and check that everything is ready to run.

Prebuilt binaries are published for x86\_64 Linux, aarch64 macOS, and x86\_64
Windows on every [release](https://github.com/udoprog/mediavert/releases),
along with `.rpm` and `.deb` packages for Linux.

## With the install script

On Linux and macOS, the quickest way is the install script:

```sh
curl -fsSL https://udoprog.github.io/mediavert/install.sh | sh
```

It downloads the latest release for your platform and installs `mediavert` (and
`bookvert` and `audiovert`) into `~/.local/bin`. Two environment variables
change what it does:

* `MEDIAVERT_INSTALL_DIR` installs somewhere else, such as
  `MEDIAVERT_INSTALL_DIR=~/bin`.
* `MEDIAVERT_VERSION` installs a specific release tag instead of the latest,
  such as `0.0.12` or a dated build like `2026-11-28`.

```sh
curl -fsSL https://udoprog.github.io/mediavert/install.sh | MEDIAVERT_VERSION=0.0.12 sh
```

If the install directory isn't on your `PATH`, the script prints a reminder.
Add it to your shell profile, for example:

```sh
export PATH="$HOME/.local/bin:$PATH"
```

## By hand or Linux packages

Download the `.tar.gz`, `.zip`, `.rpm`, or `.deb` archive for your platform
from the [releases page](https://github.com/udoprog/mediavert/releases). On
Windows, unpack the `.zip` archive and place `mediavert.exe` (and optionally
`bookvert.exe` and `audiovert.exe`) on your `PATH`.

## From crates.io or source

With a recent Rust toolchain and a C++ compiler (needed to build the bundled
`unrar` library), install directly from crates.io:

```sh
cargo install --locked mediavert
```

You can also install either subtool on its own:

```sh
cargo install --locked bookvert
cargo install --locked audiovert
```

## Optional runtime dependency: `ffmpeg`

* `mediavert books` (`bookvert`) has **no external runtime dependencies**.
* `mediavert audio` (`audiovert`) calls `ffmpeg` whenever it converts audio
  from one format to another (for example, FLAC to MP3). If you only link or
  copy files without converting, `ffmpeg` is not called. Make sure `ffmpeg` is
  on your `PATH`, or pass `--ffmpeg-bin <path>` to point to a specific binary.

## Check that it works

```sh
mediavert --version
mediavert books --help
mediavert audio --help
```

## Next

* Package comics and manga into `.cbz` archives: [Converting books](books.md).
* Convert and organize music libraries: [Converting audio](audio.md).
