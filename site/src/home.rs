use wasm_bindgen_futures::{JsFuture, spawn_local};
use yew::prelude::*;

use sockel::{
    Button, ButtonVariant, Card, CardGrid, Cluster, CodeSnippet, Gap, GridSize, Inset, SectionHead,
    Stack,
};

use crate::{GITHUB, class, github_logo};

const INSTALL: &str = "curl -fsSL https://udoprog.github.io/mediavert/install.sh | sh";
const FROM_SOURCE: &str = "cargo install --locked mediavert";

/// The strengths, as the crate docs give them.
const STRENGTHS: &[(&str, &str)] = &[
    (
        "Reads archives directly",
        "Reads .zip, .rar, and .7z archives—as well as comic archives .cbz, .cbr, and .cb7—directly in memory, without unpacking them into temporary folders first.",
    ),
    (
        "Safe by default",
        "Preview changes with --dry-run, catch destination collisions before writing, leave existing files alone unless --force is set, and write outputs through temporary .part files so interrupted runs leave no half-written files behind.",
    ),
    (
        "Interactive or scripted book selection",
        "Review detected volumes and choose between duplicate releases in an interactive terminal picker, or automate selection with --pick rules such as most-pages, largest, or a filename pattern.",
    ),
    (
        "Comic metadata built in",
        "Writes a ComicInfo.xml metadata file into every .cbz archive—with series, volume number, and page count, plus optional author, artist, publisher, genre, language, and manga reading direction.",
    ),
    (
        "Audio conversion and tag sorting",
        "Converts lossless FLAC and WAV files using ffmpeg (to 320 kbps MP3 by default, or OGG and AAC with custom bitrates), and optionally sorts tracks into Artist/Album (Year) folders from their embedded tags with --meta.",
    ),
    (
        "Careful file handling",
        "Hard-links unchanged lossy tracks by default to avoid duplicating disk space, or copies them to another filesystem. With --trash-source, source files are moved to a trash folder (never overwriting existing files) only after every task using them succeeds.",
    ),
];

struct Demo {
    title: &'static str,
    about: &'static str,
    transcript: &'static str,
    chapter: (&'static str, &'static str),
}

/// Shortened sessions, which the manual's chapters explain.
const DEMOS: &[Demo] = &[
    Demo {
        title: "Sort music from folders and archives by tags",
        about: "Preview how mediavert audio reads directories and zip, rar, or 7z archives, checks for collisions, and lays out tracks from embedded tags.",
        transcript: "> mediavert audio --meta --dry-run -k \\
    examples/unsorted --to examples/sorted
✗ mediavert scanning · 36 tasks · 9 errors
✓ .../12 Vinyl 01/... - 01 - 1 Ghosts I.mp3 writing (dry run) 1/36
  · copied from examples/unsorted/Ghosts 1.zip:/01 - Ghosts I.mp3
...
✓ mediavert writing (dry run) · 36 ok",
        chapter: ("audio", "Converting audio"),
    },
    Demo {
        title: "Package comics and manga into .cbz books",
        about: "Group folders and archives by volume number, pick between duplicates with --pick or the terminal picker, and embed ComicInfo.xml metadata.",
        transcript: "> mediavert books -n -p most-pages \\
    --name \"That time I sorted books\" \\
    --manga YesAndRightToLeft --out out \\
    \"examples/That time I sorted books\"
✓ mediavert picking · 2 volumes
out/That time I sorted books 001.cbz
out/That time I sorted books 002.cbz
✓ mediavert writing · 2 ok",
        chapter: ("books", "Converting books"),
    },
    Demo {
        title: "Custom audio conversion rules",
        about: "Convert lossless files to 256 kbps Ogg Vorbis, hard-link existing lossy tracks, and move each source to the trash folder once every task reading it has succeeded.",
        transcript: "> mediavert audio \\
    -c lossless=ogg -c lossy=same \\
    --bitrates ogg=256 \\
    --trash-source --to library/ inbox/",
        chapter: ("audio", "Converting audio"),
    },
];

#[function_component]
fn CopyButton(props: &CopyProps) -> Html {
    let label = use_state(|| "Copy");

    let onclick = {
        let label = label.clone();
        let text = props.text.clone();

        Callback::from(move |_: MouseEvent| {
            let Some(window) = web_sys::window() else {
                return;
            };

            let promise = window.navigator().clipboard().write_text(&text);
            let label = label.clone();

            spawn_local(async move {
                match JsFuture::from(promise).await {
                    Ok(_) => label.set("Copied"),
                    Err(_) => label.set("Press Ctrl+C"),
                }
            });
        })
    };

    html! {
        <Button {onclick}>{ *label }</Button>
    }
}

#[derive(Properties, PartialEq)]
struct CopyProps {
    text: AttrValue,
}

#[function_component]
pub fn Home() -> Html {
    html! {
        <main class={class::HOME}>
            <section class={class::HERO}>
                <Stack gap={Gap::Loose}>
                    <h1 class={class::HERO_TITLE}>{ "Batch-convert comic books and music libraries" }</h1>
                    <p class={class::LEAD}>
                        { "mediavert is a command-line tool for organizing media stored across folders \
                           and .zip, .rar, or .7z archives. It bundles two subcommands: mediavert books \
                           packages comic and manga images into .cbz comic-book archives, and mediavert \
                           audio converts lossless music and sorts tracks by their embedded tags." }
                    </p>
                    <Cluster>
                        <Button variant={ButtonVariant::Primary} href="#/manual/">{ "Read the manual" }</Button>
                        <Button href="#install">{ "Install" }</Button>
                        <Button variant={ButtonVariant::Ghost} href={GITHUB} icon={github_logo()}>{ "GitHub" }</Button>
                    </Cluster>
                </Stack>
            </section>

            <section class={class::SECTION}>
                <Stack gap={Gap::Loose}>
                    <SectionHead title={html! { "Why mediavert" }} />
                    <CardGrid size={GridSize::Wide}>
                        { for STRENGTHS.iter().map(|(title, text)| html! {
                            <Card tag="li" gap={Gap::Snug}>
                                <strong>{ *title }</strong>
                                <p class={class::MUTED}>{ *text }</p>
                            </Card>
                        }) }
                    </CardGrid>
                </Stack>
            </section>

            <section class={class::SECTION}>
                <Stack gap={Gap::Loose}>
                    <SectionHead title={html! { "See it work" }} />
                    <CardGrid size={GridSize::Wide}>
                        { for DEMOS.iter().map(|demo| html! {
                            <Card tag="li" gap={Gap::Tight} inset={Inset::Compact}>
                                <strong>{ demo.title }</strong>
                                <p class={class::MUTED}>{ demo.about }</p>
                                <CodeSnippet code={demo.transcript} class={class::TERMINAL} />
                                <a href={format!("#/manual/{}", demo.chapter.0)}>
                                    { format!("{} →", demo.chapter.1) }
                                </a>
                            </Card>
                        }) }
                    </CardGrid>
                </Stack>
            </section>

            <section class={class::SECTION} id="install">
                <Stack gap={Gap::Loose} flush=true>
                    <SectionHead title={html! { "Install" }} />
                    <p>
                        { "On Linux and macOS, install the latest release into " }
                        <code>{ "~/.local/bin" }</code>
                        { ":" }
                    </p>
                    <Cluster nowrap=true class={class::COMMAND}>
                        <CodeSnippet code={INSTALL} class={classes!(class::TERMINAL, sockel::class::GROW)} />
                        <CopyButton text={INSTALL} />
                    </Cluster>
                    <p class={class::MUTED}>
                        { "Set " }<code>{ "MEDIAVERT_INSTALL_DIR" }</code>{ " to install elsewhere, or " }
                        <code>{ "MEDIAVERT_VERSION" }</code>
                        { " to pin a release tag. On Windows, download the zip from the " }
                        <a href={format!("{GITHUB}/releases")}>{ "releases" }</a>
                        { ", or grab the .rpm / .deb packages on Linux." }
                    </p>
                    <p>{ "Or install from crates.io with Cargo:" }</p>
                    <Cluster nowrap=true class={class::COMMAND}>
                        <CodeSnippet code={FROM_SOURCE} class={classes!(class::TERMINAL, sockel::class::GROW)} />
                        <CopyButton text={FROM_SOURCE} />
                    </Cluster>
                    <p>
                        <a href="#/manual/installing">{ "Installing mediavert →" }</a>
                    </p>
                </Stack>
            </section>
        </main>
    }
}
