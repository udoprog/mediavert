use wasm_bindgen_futures::{JsFuture, spawn_local};
use yew::prelude::*;

use sockel::{
    Button, ButtonVariant, Card, CardGrid, Cluster, CodeSnippet, Gap, GridSize, Inset, SectionHead,
    Stack,
};

use crate::{GITHUB, class};

const INSTALL: &str = "curl -fsSL https://udoprog.github.io/mediavert/install.sh | sh";
const FROM_SOURCE: &str = "cargo install --locked mediavert";

/// The strengths, as the crate docs give them.
const STRENGTHS: &[(&str, &str)] = &[
    (
        "Archives without unpacking",
        "Read .zip, .cbz, .rar, .cbr, .7z, and .cb7 archives directly in memory—no temporary extraction directories or leftover files.",
    ),
    (
        "Safe by default",
        "Preview every plan with --dry-run, catch output collisions before work starts, write atomically via .part files, and never overwrite existing outputs without --force.",
    ),
    (
        "Interactive TUI or scripted policies",
        "When multiple chapters or editions collide for the same volume, pick visually in a terminal UI or automate it with --pick predicates.",
    ),
    (
        "ComicInfo.xml built in",
        "Embed series, author, artist, publisher, genre, language, and manga reading direction directly into generated .cbz books.",
    ),
    (
        "Tag-aware music sorting",
        "Turn scattered FLAC, WAV, MP3, OGG, and AAC folders and archives into cleanly structured Artist/Album (Year) libraries with --meta.",
    ),
    (
        "Non-destructive cleanup",
        "Hard-link unchanged lossy tracks by default, and move converted sources to a clash-free trash directory only after every task succeeds.",
    ),
];

struct Demo {
    title: &'static str,
    about: &'static str,
    transcript: &'static str,
    chapter: (&'static str, &'static str),
}

/// Sessions taken from the manual's chapters, which explain them.
const DEMOS: &[Demo] = &[
    Demo {
        title: "Sort and convert music by tags",
        about: "Read directories and zip/rar/7z archives, transcode lossless audio, and lay out tracks from embedded tags.",
        transcript: "> mediavert audio --meta --dry-run -k \\
    examples/unsorted --to examples/sorted
Task #1/#18: transfer (hard-link)
  from: examples/unsorted/Ghosts 1.zip (01 - Ghosts I.mp3)
  to: examples/sorted/Nine Inch Nails/Ghosts I–IV (2008)/...",
        chapter: ("audio", "Converting audio"),
    },
    Demo {
        title: "Package comics and manga into .cbz",
        about: "Group folders and archives by volume, resolve duplicates by policy or TUI, and embed ComicInfo.xml.",
        transcript: "> mediavert books -n -p most-pages \\
    --name \"My Series\" --manga YesAndRightToLeft \\
    --out out/ raw/
[write] out/My Series 001.cbz (24 pages)
[write] out/My Series 002.cbz (22 pages)",
        chapter: ("books", "Converting books"),
    },
    Demo {
        title: "Custom audio conversion rules",
        about: "Target any combination of FLAC, WAV, MP3, OGG, and AAC with per-format bitrates and safe trashing.",
        transcript: "> mediavert audio \\
    -c lossless=mp3 -c flac=ogg \\
    --bitrates mp3=320 --bitrates ogg=192 \\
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
                    <h1 class={class::HERO_TITLE}>{ "Batch-convert comics and music without the mess" }</h1>
                    <p class={class::LEAD}>
                        { "mediavert turns scattered folders and zip, rar, and 7z archives into \
                           cleanly named .cbz books and tag-organized music libraries—with an \
                           interactive TUI, scripted pick policies, dry runs, and non-destructive \
                           trashing." }
                    </p>
                    <Cluster>
                        <Button variant={ButtonVariant::Primary} href="#/manual/">{ "Read the manual" }</Button>
                        <Button href="#install">{ "Install" }</Button>
                        <Button variant={ButtonVariant::Ghost} href={GITHUB}>{ "GitHub" }</Button>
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
                    <div class={class::DEMOS}>
                        { for DEMOS.iter().map(|demo| html! {
                            <Card gap={Gap::Tight} inset={Inset::Compact}>
                                <strong>{ demo.title }</strong>
                                <p class={class::MUTED}>{ demo.about }</p>
                                <CodeSnippet code={demo.transcript} class={class::TERMINAL} />
                                <a href={format!("#/manual/{}", demo.chapter.0)}>
                                    { format!("{} →", demo.chapter.1) }
                                </a>
                            </Card>
                        }) }
                    </div>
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
                    <p>{ "Or install from crates.io with cargo:" }</p>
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
