//! The default stickers (lib/default-stickers.ts, DefaultStickerImage.svelte): packs the API ships, which anyone may
//! send anywhere, in a room or a conversation, whatever Space they're in (GET /api/stickers/default). A message names
//! one by its ID, "<pack>/<sticker>", in default_sticker_id, beside sticker_attachment_id, a Space's sticker's image: a
//! message has one sticker at most.
//!
//! The app carries a sticker to send as one string, from the picker to the request: a Space's sticker's attachment ID
//! (a UUID) or a default sticker's ID, which always has its "/" (`is_default_sticker_id`).
//!
//! The packs' list is kept an hour, as the API lets it be, and asked for again early for a sticker it doesn't have, once
//! a minute at most; one it still doesn't have is drawn from its files by name. Each file is fetched once and kept (in
//! ui::picture's bytes), both themes' pictures of a sticker before it shows, so a change of theme redraws it at once. A
//! failed fetch is tried again 2, 5 and 15 seconds later; then the sticker shows its dashed "Sticker" box.
//!
//! The source draws a sticker's SVG, which plays its own CSS animation; resvg plays none, so the port draws the API's
//! animated WebP of it, the same animation (as the mobile app does). With motion reduced (#399) it draws the sticker's
//! still picture, and its animated WebP while the pointer is on it (stickerFile).
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{AnyElement, App, InteractiveElement as _, IntoElement, ObjectFit, ParentElement, SharedString, StatefulInteractiveElement as _, Styled, StyledImage as _, div, px};
use serde::Deserialize;

use crate::i18n::t;
use crate::theme::Theme;

/// One format's file of a default sticker, for a light and a dark background: its path on the API, with its ?v=.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct ThemeFiles {
    #[serde(default)]
    pub light: String,
    #[serde(default)]
    pub dark: String,
}

/// A default sticker's files: svg, its picture animated with CSS; webp, the same animation as an animated WebP; still,
/// its picture with reduced motion.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Files {
    #[serde(default)]
    pub svg: ThemeFiles,
    #[serde(default)]
    pub webp: ThemeFiles,
    #[serde(default)]
    pub still: ThemeFiles,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct DefaultSticker {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub files: Files,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Pack {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub stickers: Vec<DefaultSticker>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Manifest {
    #[serde(default)]
    pub packs: Vec<Pack>,
}

/// Whether a sticker to send is a default sticker's ID (`<pack>/<sticker>`: lower-case letters, digits and hyphens,
/// each part starting with a letter or a digit), not a Space's sticker's attachment ID (a UUID).
pub fn is_default_sticker_id(sticker: &str) -> bool {
    let part = |s: &str| s.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    matches!(sticker.split_once('/'), Some((pack, id)) if part(pack) && part(id))
}

/// stickerFields: the request's field a sticker to send goes in: default_sticker_id, or sticker_attachment_id.
pub fn sticker_field(sticker: &str) -> &'static str {
    if is_default_sticker_id(sticker) { "default_sticker_id" } else { "sticker_attachment_id" }
}

/// The default sticker of id in the manifest, or None when no pack has it.
pub fn find<'a>(m: &'a Manifest, id: &str) -> Option<&'a DefaultSticker> {
    m.packs.iter().flat_map(|p| &p.stickers).find(|s| s.id == id)
}

/// Whether a default sticker matches what's typed (trimmed, lower-cased): its name or one of its tags has it.
pub fn matches(s: &DefaultSticker, query: &str) -> bool {
    query.is_empty() || s.name.to_lowercase().contains(query) || s.tags.iter().any(|t| t.to_lowercase().contains(query))
}

/// stickerByName: a default sticker by its ID alone, for one the manifest doesn't have: its files by their names,
/// which the API serves.
pub fn by_name(id: &str) -> DefaultSticker {
    let files = |suffix: &str| ThemeFiles { light: format!("/stickers/{id}/light{suffix}"), dark: format!("/stickers/{id}/dark{suffix}") };
    DefaultSticker { id: id.to_string(), files: Files { svg: files(".svg"), webp: files(".webp"), still: files(".still.webp") }, ..Default::default() }
}

/// How long the manifest is kept before it's asked for again: the hour the API lets it be kept, so a new pack shows.
pub const MANIFEST_MAX_AGE: Duration = Duration::from_secs(60 * 60);
/// A sticker the manifest doesn't have asks for it again at most this often (a newer pack than the one kept).
const MISS_REFETCH: Duration = Duration::from_secs(60);
/// A failed sticker is tried again after each of these; past the last, it shows its fallback.
const RETRY: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15)];
/// How long a request waits for the API.
const ANSWER: Duration = Duration::from_secs(20);

/// A sticker's drawing: on its way, its pictures' URLs for a light and a dark background, or given up.
#[derive(Clone, Debug, PartialEq)]
enum Draw {
    Loading,
    Ready { name: String, light: SharedString, dark: SharedString },
    Failed,
}

#[derive(Default)]
struct Stickers {
    manifest: Option<(Manifest, Instant)>,
    /// The manifest on its way, so a picker's opening asks once.
    asking: bool,
    missed_at: Option<Instant>,
    draws: HashMap<String, Draw>,
}

fn stickers() -> std::sync::MutexGuard<'static, Stickers> {
    static STICKERS: OnceLock<Mutex<Stickers>> = OnceLock::new();
    STICKERS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Held while the manifest is fetched, so stickers drawn together share one request.
static FETCHING: Mutex<()> = Mutex::new(());

/// Wakes the windows' redraw.
static WAKE: OnceLock<smol::channel::Sender<()>> = OnceLock::new();

/// Draws the windows again, from any thread: what a sticker's or a Duvet link's card (duvet_cards.rs) waited for came.
pub(crate) fn redraw() {
    if let Some(tx) = WAKE.get() {
        let _ = tx.try_send(());
    }
}

/// The loop that draws the windows again once a manifest, a sticker or a card came, or gave up.
pub fn init(cx: &mut App) {
    let (tx, rx) = smol::channel::bounded::<()>(16);
    let _ = WAKE.set(tx);
    cx.spawn(async move |cx| {
        while rx.recv().await.is_ok() {
            while rx.try_recv().is_ok() {}
            if cx.update(|cx| cx.refresh_windows()).is_err() {
                break;
            }
        }
    })
    .detach();
}

/// The bytes at the API's path, asked with no session (the API answers anyone), 8 MiB at most.
fn fetch(path: &str) -> anyhow::Result<Vec<u8>> {
    let agent = ureq::AgentBuilder::new().timeout_connect(ANSWER).timeout_read(ANSWER).build();
    let res = agent.get(&format!("{}{path}", crate::common::host_url())).call()?;
    let mut bytes = vec![];
    std::io::Read::read_to_end(&mut std::io::Read::take(res.into_reader(), 8 * 1024 * 1024), &mut bytes)?;
    Ok(bytes)
}

/// The manifest as kept, while it's under an hour old.
pub fn manifest() -> Option<Manifest> {
    stickers().manifest.as_ref().filter(|(_, at)| at.elapsed() < MANIFEST_MAX_AGE).map(|(m, _)| m.clone())
}

/// Whether the manifest is on its way, none kept yet: the picker says it has no stickers only once it came.
pub fn loading() -> bool {
    let s = stickers();
    s.asking && s.manifest.is_none()
}

/// loadDefaultStickers: the manifest, kept MANIFEST_MAX_AGE, or asked for again at once when `fresh`; a failure isn't
/// kept, so the next call asks again. It blocks: called off the UI thread.
fn load_manifest(fresh: bool) -> anyhow::Result<Manifest> {
    let _one = FETCHING.lock().unwrap_or_else(|e| e.into_inner());
    if !fresh {
        if let Some(m) = manifest() {
            return Ok(m);
        }
    }
    let got = fetch("/api/stickers/default").and_then(|b| Ok(serde_json::from_slice::<Manifest>(&b)?));
    let mut s = stickers();
    s.asking = false;
    if let Ok(m) = &got {
        s.manifest = Some((m.clone(), Instant::now()));
    }
    drop(s);
    redraw();
    got
}

/// The picker's opening: the manifest asked for once it's missing or past its hour.
pub fn want_manifest() {
    {
        let mut s = stickers();
        if s.asking || s.manifest.as_ref().is_some_and(|(_, at)| at.elapsed() < MANIFEST_MAX_AGE) {
            return;
        }
        s.asking = true;
    }
    std::thread::spawn(|| {
        if let Err(e) = load_manifest(false) {
            log::warn!("[stickers] the default stickers didn't load: {e}");
        }
    });
}

/// resolveDefaultSticker: the manifest's; else, once a minute at most, the manifest asked for again (a pack newer than
/// the one kept); else the sticker by its files' names.
fn resolve(id: &str) -> anyhow::Result<DefaultSticker> {
    let m = load_manifest(false)?;
    if let Some(found) = find(&m, id) {
        return Ok(found.clone());
    }
    let again = {
        let mut s = stickers();
        let due = s.missed_at.is_none_or(|at| at.elapsed() >= MISS_REFETCH);
        if due {
            s.missed_at = Some(Instant::now());
        }
        due
    };
    if again {
        if let Some(found) = find(&load_manifest(true)?, id) {
            return Ok(found.clone());
        }
    }
    Ok(by_name(id))
}

/// The file of a sticker the port draws for a background: its animated WebP (see the module's comment), or its still
/// picture (`still`).
fn drawn_file(sticker: &DefaultSticker, dark: bool, still: bool) -> &str {
    let files = if still { &sticker.files.still } else { &sticker.files.webp };
    if dark { &files.dark } else { &files.light }
}

/// One attempt at a sticker's animation or its still picture: resolved, then both themes' pictures fetched into
/// ui::picture's bytes.
fn attempt(id: &str, still: bool) -> anyhow::Result<Draw> {
    let sticker = resolve(id)?;
    let mut urls = vec![];
    for dark in [false, true] {
        let path = drawn_file(&sticker, dark, still);
        let url: SharedString = format!("{}{path}", crate::common::host_url()).into();
        if !crate::ui::picture::is_fetched(&url) {
            crate::ui::picture::keep_fetched(url.clone(), Arc::new(fetch(path)?));
        }
        urls.push(url);
    }
    let dark = urls.pop().unwrap_or_default();
    let light = urls.pop().unwrap_or_default();
    Ok(Draw::Ready { name: sticker.name, light, dark })
}

/// Where a sticker's still picture is kept among the drawings: apart from its animation's, under its ID.
fn still_key(id: &str) -> String {
    format!("{id} still")
}

/// A sticker's drawing, its animation's or its still picture's (`still`), asked for the first time it's drawn: tried,
/// and again after each of RETRY, then given up.
fn draw_of(id: &str, still: bool) -> Draw {
    let key = if still { still_key(id) } else { id.to_string() };
    {
        let mut s = stickers();
        if let Some(d) = s.draws.get(&key) {
            return d.clone();
        }
        s.draws.insert(key.clone(), Draw::Loading);
    }
    let id = id.to_string();
    std::thread::spawn(move || {
        let mut tries = 0;
        let draw = loop {
            match attempt(&id, still) {
                Ok(d) => break d,
                Err(e) => match RETRY.get(tries) {
                    Some(wait) => {
                        tries += 1;
                        std::thread::sleep(*wait);
                    }
                    None => {
                        log::warn!("[stickers] {id} wasn't drawn: {e}");
                        break Draw::Failed;
                    }
                },
            }
        };
        stickers().draws.insert(key, draw);
        redraw();
    });
    Draw::Loading
}

/// Forgets the stickers that gave up, so they're tried again (a new gateway session).
pub fn forget_failed() {
    stickers().draws.retain(|_, d| *d != Draw::Failed);
}

/// The name of a default sticker drawn as its picture (`found.name`), which its menu copies: "" for one drawn by its
/// files' names alone; none while it's on its way or once it's given up, when no picture shows.
pub fn drawn_name(id: &str) -> Option<String> {
    let s = stickers();
    [s.draws.get(id), s.draws.get(&still_key(id))].into_iter().flatten().find_map(|d| match d {
        Draw::Ready { name, .. } => Some(name.clone()),
        _ => None,
    })
}

/// DefaultStickerImage: a default sticker's picture for the theme, `size` a side, with its name as its tooltip. With
/// motion reduced, its still picture, and its animation while the pointer is on it; the animation alone, as any picture
/// that moves, while the still picture is on its way. While it loads, an empty box; given up, a dashed box that says
/// "Sticker".
pub fn sticker_image(id: &str, size: f32, th: &Theme) -> AnyElement {
    let on_dark = th.mode == crate::theme::Mode::Dark;
    let animation = draw_of(id, false);
    let still = if crate::motion::reduced() { draw_of(id, true) } else { Draw::Failed };
    let ready = |d: &Draw| match d {
        Draw::Ready { name, light, dark } => Some((name.clone(), if on_dark { dark.clone() } else { light.clone() })),
        _ => None,
    };
    let picture = |src: SharedString| crate::ui::picture::picture(src, size, size, ObjectFit::Contain).size_full().object_fit(ObjectFit::Contain);
    let tip = |name: String| crate::ui::tooltip::tip(if name.is_empty() { t("chat_sticker_alt") } else { name }, None);
    let boxed = div().id(SharedString::from(format!("dstk-{id}-{size}"))).size(px(size)).flex_none();
    match (ready(&still), ready(&animation)) {
        // Its own motion: the still picture at rest, the animation (once it came) under the pointer.
        (Some((name, rest)), moving) => {
            let pointed = moving.map_or(rest.clone(), |(_, src)| src);
            crate::ui::lit(boxed)
                .child(crate::ui::lit_part(picture(rest).own_motion(), picture(pointed).own_motion()))
                .tooltip(tip(name))
                .into_any_element()
        }
        (None, Some((name, src))) => boxed.child(picture(src)).tooltip(tip(name)).into_any_element(),
        (None, None) if animation == Draw::Failed && still == Draw::Failed => div()
            .size(px(size))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .rounded(crate::theme::radius::CARD)
            .border_1()
            .border_dashed()
            .border_color(th.c.line)
            .text_size(px(12.))
            .text_color(th.c.ink2)
            .child(t("chat_sticker_alt"))
            .into_any_element(),
        (None, None) => div().size(px(size)).flex_none().into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_sticker_ids_go_as_default_sticker_id() {
        for id in ["ghost/wave", "ghost/heart-eyes", "ghost/67", "a1/b"] {
            assert!(is_default_sticker_id(id), "{id}");
            assert_eq!(sticker_field(id), "default_sticker_id");
        }
        for id in ["01a22a25-46be-70fd-9b9c-a50c6209894b", "ghost", "ghost/wave/light.svg", "Ghost/Wave", "/wave", "ghost/", "-a/b", "a/-b", ""] {
            assert!(!is_default_sticker_id(id), "{id}");
        }
        assert_eq!(sticker_field("01a22a25-46be-70fd-9b9c-a50c6209894b"), "sticker_attachment_id");
    }

    fn manifest() -> Manifest {
        serde_json::from_value(serde_json::json!({ "packs": [
            { "id": "ghost", "name": "Ghost", "stickers": [
                { "id": "ghost/wave", "name": "Wave", "tags": ["hello", "Hi"], "files": {
                    "svg": { "light": "/stickers/ghost/wave/light.svg?v=1", "dark": "/stickers/ghost/wave/dark.svg?v=1" },
                    "webp": { "light": "/stickers/ghost/wave/light.webp?v=1", "dark": "/stickers/ghost/wave/dark.webp?v=1" },
                    "still": { "light": "/stickers/ghost/wave/light.still.webp?v=1", "dark": "/stickers/ghost/wave/dark.still.webp?v=1" } } },
                { "id": "ghost/love", "name": "Love", "tags": [] }
            ] }
        ] }))
        .unwrap()
    }

    #[test]
    fn the_manifest_reads_and_finds() {
        let m = manifest();
        assert_eq!(find(&m, "ghost/wave").map(|s| s.name.as_str()), Some("Wave"));
        assert!(find(&m, "ghost/none").is_none());
        // The files with their ?v=, the animated WebP drawn.
        let wave = find(&m, "ghost/wave").unwrap();
        assert_eq!(drawn_file(wave, true, false), "/stickers/ghost/wave/dark.webp?v=1");
        assert_eq!(drawn_file(wave, false, false), "/stickers/ghost/wave/light.webp?v=1");
        // With motion reduced, its still picture (stickerFile, #399).
        assert_eq!(drawn_file(wave, true, true), "/stickers/ghost/wave/dark.still.webp?v=1");
        assert_eq!(drawn_file(wave, false, true), "/stickers/ghost/wave/light.still.webp?v=1");
    }

    #[test]
    fn a_search_reads_names_and_tags() {
        let m = manifest();
        let wave = find(&m, "ghost/wave").unwrap();
        assert!(matches(wave, ""));
        assert!(matches(wave, "wav"));
        assert!(matches(wave, "hi"));
        assert!(matches(wave, "hello"));
        assert!(!matches(wave, "love"));
    }

    #[test]
    fn a_message_with_text_beside_its_sticker_shows_its_text() {
        use crate::chat::model::GatewayMessage;
        let sticker = GatewayMessage { default_sticker_id: Some("ghost/wave".into()), ..Default::default() };
        assert!(sticker.is_sticker() && sticker.only_sticker());
        assert_eq!(sticker.sticker().as_deref(), Some("ghost/wave"));
        let with_text = GatewayMessage { content: Some("look".into()), ..sticker.clone() };
        assert!(with_text.is_sticker() && !with_text.only_sticker());
        let blank = GatewayMessage { content: Some("  ".into()), ..sticker.clone() };
        assert!(blank.only_sticker());
        let space = GatewayMessage { sticker_attachment_id: Some("01a22a25-46be-70fd-9b9c-a50c6209894b".into()), ..Default::default() };
        assert_eq!(space.sticker().as_deref(), Some("01a22a25-46be-70fd-9b9c-a50c6209894b"));
        let mut dropped = sticker.clone();
        dropped.drop_sticker();
        assert!(!dropped.is_sticker());
    }

    #[test]
    fn a_sticker_the_manifest_lacks_goes_by_its_files_names() {
        let s = by_name("ghost/new");
        assert_eq!(s.files.svg.dark, "/stickers/ghost/new/dark.svg");
        assert_eq!(s.files.webp.light, "/stickers/ghost/new/light.webp");
        assert_eq!(s.files.still.dark, "/stickers/ghost/new/dark.still.webp");
    }
}
