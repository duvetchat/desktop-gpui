//! Pictures drawn at the size they're shown. GPUI hands an `img`'s whole decoded picture to the GPU, which shrinks it
//! with one bilinear sample per pixel and no mipmaps: a 1024 px avatar in a 32 px circle took one texel in 32 and drew
//! grainy, jagged edges, where a browser filters the whole area. `picture` asks for the box the picture fills, in the
//! window's pixels, and its loader shrinks every frame to it with a Catmull-Rom filter before GPUI sees it; a picture
//! already smaller is left as it is. The bytes are fetched once for every size they're shown at (`Fetched`), and those
//! of files that never change are kept on disk (ui::picture_disk), which a picture let go of in memory reads again.
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex};

use futures::AsyncReadExt;
use gpui::{
    App, Asset, Bounds, DispatchPhase, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior, ImageCacheError, ImageSource,
    ImageStyle, Img, InspectorElementId, InteractiveElement, Interactivity, IntoElement, LayoutId, MouseMoveEvent, ObjectFit, Pixels,
    RenderImage, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, StyledImage, Window, img,
};
use image::{Frame, RgbaImage};
use smallvec::SmallVec;

/// How a picture fills its box, which decides the size it's shrunk to: covered, it keeps the larger of the two ratios
/// (what's cut off is never drawn), contained, the smaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    Cover,
    Contain,
}

/// A picture's source and the box it's drawn in, in device pixels. Two sources that `kept_by` takes for one file are
/// one picture: the one loaded first is drawn for both.
#[derive(Clone, Debug)]
pub struct Sized {
    pub src: SharedString,
    pub width: u32,
    pub height: u32,
    pub fit: Fit,
}

impl PartialEq for Sized {
    fn eq(&self, other: &Self) -> bool {
        kept_by(&self.src) == kept_by(&other.src) && (self.width, self.height, self.fit) == (other.width, other.height, other.fit)
    }
}

impl Eq for Sized {}

impl std::hash::Hash for Sized {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        kept_by(&self.src).hash(state);
        (self.width, self.height, self.fit).hash(state);
    }
}

/// The address a picture is kept by: the API's own addresses (an attachment's, a copy of another host's image) without
/// their `exp` and `sig`, which the API signs anew each time it hands the same file out (each page, each event).
/// Kept by the whole address, every fresh signature decoded and kept the same file again.
pub fn kept_by(src: &str) -> std::borrow::Cow<'_, str> {
    let Some((path, query)) = src.split_once('?') else { return src.into() };
    if !src.starts_with(api_host().as_str()) || !query.split('&').any(signature_part) {
        return src.into();
    }
    let rest: Vec<&str> = query.split('&').filter(|p| !signature_part(p)).collect();
    if rest.is_empty() { path.into() } else { format!("{path}?{}", rest.join("&")).into() }
}

fn signature_part(part: &str) -> bool {
    matches!(part.split('=').next(), Some("exp" | "sig"))
}

/// The API's address, read once: it doesn't change while the app runs.
fn api_host() -> &'static String {
    static HOST: LazyLock<String> = LazyLock::new(crate::common::host_url);
    &HOST
}

/// The size a `width`×`height` picture is shrunk to for a `box_w`×`box_h` box: never larger than it is.
pub fn shrunk_size(width: u32, height: u32, box_w: u32, box_h: u32, fit: Fit) -> (u32, u32) {
    picture_shrink::shrunk_size(width, height, box_w, box_h, fit == Fit::Cover)
}

/// The bytes of the pictures loaded lately, so one shown at two sizes is fetched once: `FETCHED_MAX` at most, the oldest
/// going first.
struct Fetched {
    bytes: HashMap<SharedString, Arc<Vec<u8>>>,
    order: VecDeque<SharedString>,
    total: usize,
}

/// 16 MiB: the bytes of files that never change are on disk too, where a picture shown again finds them.
const FETCHED_MAX: usize = 16 * 1024 * 1024;

static FETCHED: LazyLock<Mutex<Fetched>> = LazyLock::new(|| Mutex::new(Fetched { bytes: HashMap::new(), order: VecDeque::new(), total: 0 }));

/// A picture's bytes as kept: in memory, else on disk (read there on the loaders' threads, never the window's).
fn fetched(src: &SharedString) -> Option<Arc<Vec<u8>>> {
    let key = kept_by(src);
    if let Some(bytes) = FETCHED.lock().ok().and_then(|f| f.bytes.get(key.as_ref()).cloned()) {
        return Some(bytes);
    }
    if !crate::ui::picture_disk::keeps(&key, api_host()) {
        return None;
    }
    let bytes = Arc::new(crate::ui::picture_disk::read(&key)?);
    keep_in_memory(key.into_owned().into(), bytes.clone());
    Some(bytes)
}

/// Whether a picture's bytes are kept, so drawing it fetches nothing (chat::default_stickers fetches its own).
pub fn is_fetched(src: &SharedString) -> bool {
    let key = kept_by(src);
    FETCHED.lock().is_ok_and(|f| f.bytes.contains_key(key.as_ref())) || (crate::ui::picture_disk::keeps(&key, api_host()) && crate::ui::picture_disk::has(&key))
}

/// Keeps a picture's bytes fetched elsewhere, which drawing it then takes (chat::default_stickers), on disk too when its
/// file never changes.
pub fn keep_fetched(src: SharedString, bytes: Arc<Vec<u8>>) {
    let key: SharedString = kept_by(&src).into_owned().into();
    if crate::ui::picture_disk::keeps(&key, api_host()) {
        crate::ui::picture_disk::write(&key, &bytes);
    }
    keep_in_memory(key, bytes);
}

/// A file of the API's that never changes, as kept on disk (a video's, which media::player and `poster` read), read
/// on the caller's thread.
pub fn read_kept(src: &str) -> Option<Vec<u8>> {
    let key = kept_by(src);
    if !crate::ui::picture_disk::keeps(&key, api_host()) {
        return None;
    }
    crate::ui::picture_disk::read(&key)
}

/// Keeps a video's file of the API's on disk, on the caller's thread.
pub fn keep_on_disk(src: &str, bytes: &[u8]) {
    let key = kept_by(src);
    if crate::ui::picture_disk::keeps(&key, api_host()) {
        crate::ui::picture_disk::write_video(&key, bytes);
    }
}

/// Signing out: the bytes kept, in memory and on disk, go.
pub fn forget_fetched() {
    if let Ok(mut f) = FETCHED.lock() {
        f.bytes.clear();
        f.order.clear();
        f.total = 0;
    }
    crate::ui::picture_disk::clear();
}

fn keep_in_memory(src: SharedString, bytes: Arc<Vec<u8>>) {
    let Ok(mut f) = FETCHED.lock() else { return };
    if f.bytes.contains_key(&src) || bytes.len() > FETCHED_MAX {
        return;
    }
    f.total += bytes.len();
    f.order.push_back(src.clone());
    f.bytes.insert(src, bytes);
    while f.total > FETCHED_MAX {
        let Some(old) = f.order.pop_front() else { break };
        if let Some(b) = f.bytes.remove(&old) {
            f.total -= b.len();
        }
    }
}

/// A picture's bytes let go of with it (`unkept_picture`): those of a file that never changes are on disk still, where
/// it reads them if it shows again.
fn forget_bytes(src: &SharedString) {
    let Ok(mut f) = FETCHED.lock() else { return };
    if let Some(b) = f.bytes.remove(src) {
        f.total -= b.len();
        f.order.retain(|k| k != src);
    }
}

/// Each frame shrunk to the box, in BGRA as GPUI draws it (picture-shrink, built optimized).
pub fn shrink_frames(bytes: &[u8], box_w: u32, box_h: u32, fit: Fit) -> anyhow::Result<SmallVec<[Frame; 1]>> {
    Ok(picture_shrink::shrink_frames(bytes, box_w, box_h, fit == Fit::Cover)?.into_iter().collect())
}

pub enum PictureLoader {}

impl Asset for PictureLoader {
    type Source = Sized;
    type Output = Result<Arc<Frames>, ImageCacheError>;

    fn load(source: Self::Source, cx: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        let client = cx.http_client();
        async move {
            let res = load_picture(&source, client).await;
            // A picture that doesn't load says why, as a browser's console would: its address without the query (an
            // attachment's signature) and the reason.
            if let Err(e) = &res {
                log::warn!("[picture] {} wasn't drawn: {e}", source.src.split('?').next().unwrap_or(""));
            }
            res
        }
    }
}

async fn load_picture(source: &Sized, client: std::sync::Arc<dyn gpui::http_client::HttpClient>) -> Result<Arc<Frames>, ImageCacheError> {
    {
        {
            let bytes = match fetched(&source.src) {
                Some(b) => b,
                None => {
                    let mut response = client.get(source.src.as_ref(), ().into(), true).await.map_err(ImageCacheError::from)?;
                    let mut body = Vec::new();
                    response.body_mut().read_to_end(&mut body).await?;
                    if !response.status().is_success() {
                        return Err(anyhow::anyhow!("{} answered {}", source.src, response.status()).into());
                    }
                    let body = Arc::new(body);
                    keep_fetched(source.src.clone(), body.clone());
                    body
                }
            };
            // An SVG (a large emoji's Twemoji) is rastered at the box's size; anything else is decoded and shrunk, the
            // CPU's work: a picture of many frames takes a moment.
            let frames = if is_svg(&bytes) { svg_frames(&bytes, source.width, source.height)? } else { shrink_frames(&bytes, source.width, source.height, source.fit)? };
            Ok(Arc::new(Frames::new(frames)?))
        }
    }
}

/// Whether the bytes are an SVG's text.
fn is_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
    head.trim_start().starts_with("<svg") || (head.trim_start().starts_with("<?xml") && head.contains("<svg"))
}

/// usvg's options with a face for an SVG's text, the interface's as sans-serif (an activity's «?», activity.rs'
/// FALLBACK_SVG): their default's font database is empty, so no text was drawn.
static SVG_OPTIONS: LazyLock<resvg::usvg::Options<'static>> = LazyLock::new(|| {
    let mut options = resvg::usvg::Options::default();
    let faces = options.fontdb_mut();
    faces.load_font_source(resvg::usvg::fontdb::Source::Binary(Arc::new(crate::fonts::INTER)));
    faces.set_sans_serif_family("Inter");
    options
});

/// An SVG rastered to fit a `box_w`×`box_h` box, as one straight-alpha BGRA frame (GPUI's own SVG path swaps red and
/// blue: ui/svg_image.rs).
pub fn svg_frames(bytes: &[u8], box_w: u32, box_h: u32) -> anyhow::Result<SmallVec<[Frame; 1]>> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(bytes, &SVG_OPTIONS)?;
    let size = tree.size();
    let k = (box_w as f32 / size.width()).min(box_h as f32 / size.height());
    let (w, h) = (((size.width() * k).ceil() as u32).max(1), ((size.height() * k).ceil() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or_else(|| anyhow::anyhow!("an SVG of {w}x{h}"))?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pixmap.as_mut());
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for p in pixmap.pixels() {
        let c = p.demultiply();
        data.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    let buffer = RgbaImage::from_raw(w, h, data).ok_or_else(|| anyhow::anyhow!("an SVG's pixels"))?;
    Ok(smallvec::smallvec![Frame::new(buffer)])
}

/// A picture's frames, each a picture of its own with its delay. GPUI plays a picture of several frames by asking for
/// the window's next frame each time it lays it out, at the display's rate whatever the picture's own: the whole window
/// drew 60 times a second while a GIF showed. A picture here hands GPUI the one frame due now (`now`), which it draws as
/// a still, and asks the window to draw again when the next one is due.
pub struct Frames {
    images: SmallVec<[Arc<RenderImage>; 1]>,
    /// Each frame's delay in ms, as a browser takes it: 10 ms or less is 100 ms.
    delays: SmallVec<[u64; 1]>,
    /// The frames each window drew last, newest last (`shown`).
    shown: std::sync::Mutex<HashMap<gpui::WindowId, SmallVec<[usize; 2]>>>,
}

/// Notes a frame of an animated picture drawn in a window, whose last frames drawn are `recent`, newest last; the one
/// whose tile leaves the window's atlas, if any. GPUI keeps each frame drawn in the atlas until told to let go, so a GIF
/// that played once held every frame twice, decoded and in the atlas: now the atlas holds the two last drawn, as a frame
/// is uploaded again from its decoded copy when it comes round. Two, not one: blade's `draw` waits for the frame before
/// the one it sends, so the frame before last may still be on the GPU as the next is built.
fn shown(recent: &mut SmallVec<[usize; 2]>, frame: usize) -> Option<usize> {
    if recent.last() == Some(&frame) {
        return None;
    }
    recent.retain(|f| *f != frame);
    recent.push(frame);
    (recent.len() > 2).then(|| recent.remove(0))
}

impl Frames {
    pub fn new(frames: SmallVec<[Frame; 1]>) -> anyhow::Result<Self> {
        if frames.is_empty() {
            anyhow::bail!("a picture with no frames");
        }
        if frames.len() == 1 {
            let images = smallvec::smallvec![Arc::new(RenderImage::new(frames))];
            return Ok(Self { images, delays: smallvec::smallvec![0], shown: Default::default() });
        }
        let delays = frames.iter().map(|f| shown_for(f.delay())).collect();
        let images = frames.into_iter().map(|f| Arc::new(RenderImage::new(smallvec::smallvec![f]))).collect();
        Ok(Self { images, delays, shown: Default::default() })
    }

    /// Each frame's picture.
    pub fn images(&self) -> &[Arc<RenderImage>] {
        &self.images
    }

    /// What the frames take, decoded.
    pub fn bytes(&self) -> usize {
        self.images.iter().map(|i| i.size(0)).map(|s| s.width.0.max(0) as usize * s.height.0.max(0) as usize * 4).sum()
    }

    /// The frame shown `ms` after the app started, all pictures' frames counted from then, and how long until the next.
    fn due(&self, ms: u64) -> (usize, u64) {
        let total: u64 = self.delays.iter().sum();
        if self.images.len() < 2 || total == 0 {
            return (0, 0);
        }
        let mut t = ms % total;
        for (i, d) in self.delays.iter().enumerate() {
            if t < *d {
                return (i, d - t);
            }
            t -= d;
        }
        (0, self.delays[0])
    }

    /// The frame shown on the tick `ms` falls in, and the tick on which the next one shows (none for a still). Frames
    /// change only on ticks (`TICK_MS`), every picture's: a picture's own delays would have its window draw again
    /// whenever one of the pictures in it changed frames, which for a few GIFs and animated avatars was most of the
    /// display's frames. A frame shorter than a tick shows only if a tick falls in it, as at 20 frames a second.
    fn on_ticks(&self, ms: u64) -> (usize, Option<u64>) {
        let tick = ms - ms % TICK_MS;
        let (frame, wait) = self.due(tick);
        (frame, (wait > 0).then(|| (tick + wait).div_ceil(TICK_MS) * TICK_MS))
    }

    /// The frame shown at `ms`, as `on_ticks` has it, while the picture moves; kept still, its first, with none next.
    fn shown_at(&self, ms: u64, moving: bool) -> (usize, Option<u64>) {
        if moving { self.on_ticks(ms) } else { (0, None) }
    }

    /// The frame to draw now; for a picture of several, the window draws again on the tick its next one shows. With
    /// motion reduced, its first frame, and nothing drawn again for it, unless what holds it lets it move (`may_move`).
    pub fn now(&self, window: &mut Window, cx: &mut App) -> Arc<RenderImage> {
        if self.images.len() < 2 {
            return self.images[0].clone();
        }
        let (frame, next) = self.shown_at(START.elapsed().as_millis() as u64, may_move());
        if let Some(next) = next {
            wake_on(next, window, cx);
        }
        let id = window.window_handle().window_id();
        let gone = shown(self.shown.lock().unwrap_or_else(|e| e.into_inner()).entry(id).or_default(), frame);
        if let Some(gone) = gone.and_then(|f| self.images.get(f)) {
            if let Err(e) = window.drop_image(gone.clone()) {
                log::debug!("[picture] {e:#}");
            }
        }
        self.images[frame].clone()
    }
}

/// A frame's delay as a browser shows it: one of 10 ms or less (many GIFs say 0) is 100 ms.
fn shown_for(delay: image::Delay) -> u64 {
    let (n, d) = delay.numer_denom_ms();
    let ms = if d == 0 { 0 } else { u64::from(n) / u64::from(d) };
    if ms <= 10 { 100 } else { ms }
}

/// The ticks animated pictures change frames on, in ms from the app's start (`Frames::on_ticks`).
const TICK_MS: u64 = 50;

/// When the app started, which ticks are counted from.
static START: LazyLock<std::time::Instant> = LazyLock::new(std::time::Instant::now);

thread_local! {
    /// The views of each window that draw again on a tick, for their pictures' next frames.
    static WAKES: std::cell::RefCell<HashMap<(gpui::WindowId, u64), SmallVec<[gpui::EntityId; 4]>>> = std::cell::RefCell::new(HashMap::new());
}

/// Asks the view being drawn (the one whose frame shows a picture) to draw again on `tick`. Every view that asks for a
/// tick in a window is notified at once, by one timer, so the window draws once for all of them.
fn wake_on(tick: u64, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let view = window.current_view();
    let first = WAKES.with_borrow_mut(|w| {
        let views = w.entry((id, tick)).or_default();
        let first = views.is_empty();
        if !views.contains(&view) {
            views.push(view);
        }
        first
    });
    if !first {
        return;
    }
    let wait = (*START + std::time::Duration::from_millis(tick)).saturating_duration_since(std::time::Instant::now());
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(wait).await;
            let views = WAKES.with_borrow_mut(|w| w.remove(&(id, tick))).unwrap_or_default();
            if let Err(e) = cx.update(|_, cx| views.into_iter().for_each(|v| cx.notify(v))) {
                log::debug!("[picture] a frame's window is gone: {e}");
            }
        })
        .detach();
}

thread_local! {
    /// Whether what holds the pictures being drawn lets them move while motion is reduced, the innermost last: a
    /// `Picture` under the pointer, a text's emojis under it (chat::markdown), the message box's.
    static MOVING: std::cell::RefCell<Vec<bool>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether a picture drawn now plays its frames: always while motion isn't reduced (#399); with it reduced, only as
/// what holds it says, its first frame otherwise, as the source's still-images.ts keeps a picture that moves.
fn may_move() -> bool {
    moves(crate::motion::reduced(), held())
}

/// What the innermost holder of the pictures being drawn says, if any holds them.
fn held() -> Option<bool> {
    MOVING.with_borrow(|m| m.last().copied())
}

fn moves(reduced: bool, held: Option<bool>) -> bool {
    !reduced || held.unwrap_or(false)
}

/// Draws what `draw` draws with its pictures moving or kept still (`may_move`), as `moving` says.
pub fn moving_while<R>(moving: bool, draw: impl FnOnce() -> R) -> R {
    MOVING.with_borrow_mut(|m| m.push(moving));
    let out = draw();
    MOVING.with_borrow_mut(|m| m.pop());
    out
}

/// Whether the pointer is on what `hitbox` covers, which the pictures it holds move by while motion is reduced: the
/// move that changes that draws the view again.
pub fn pointed_at(hitbox: &Hitbox, window: &mut Window) -> bool {
    let on = hitbox.is_hovered(window);
    let (hitbox, view) = (hitbox.clone(), window.current_view());
    window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture && hitbox.is_hovered(window) != on {
            cx.notify(view);
        }
    });
    on
}

/// A picture as `picture`, `picture_bytes` and `poster` make it: an `img` which, while motion is reduced, keeps its
/// first frame but while the pointer is on it or the keyboard's focus is in what holds it (ui::focus's stops), as the
/// source shows a picture moving while its holder is pointed at or focused (#399). Nothing of that runs while motion
/// isn't reduced. One whose motion is its own (the viewer's, a default sticker's) moves as it would.
pub struct Picture {
    inner: gpui::Stateful<Img>,
    own_motion: bool,
}

impl Picture {
    /// A picture whose motion is its own component's (OWN_MOTION): it plays whatever motion is picked.
    pub fn own_motion(mut self) -> Self {
        self.own_motion = true;
        self
    }
}

impl From<gpui::Stateful<Img>> for Picture {
    fn from(inner: gpui::Stateful<Img>) -> Self {
        Picture { inner, own_motion: false }
    }
}

impl Element for Picture {
    type RequestLayoutState = <gpui::Stateful<Img> as Element>::RequestLayoutState;
    /// The img's own, and the hitbox the pointer is looked for in while motion is reduced.
    type PrepaintState = (<gpui::Stateful<Img> as Element>::PrepaintState, Option<Hitbox>);

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.inner)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        Element::source_location(&self.inner)
    }

    fn request_layout(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, Self::RequestLayoutState) {
        Element::request_layout(&mut self.inner, id, inspector_id, window, cx)
    }

    fn prepaint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut Self::RequestLayoutState, window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        let inner = Element::prepaint(&mut self.inner, id, inspector_id, bounds, request_layout, window, cx);
        let pointer = (crate::motion::reduced() && !self.own_motion).then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal));
        (inner, pointer)
    }

    fn paint(&mut self, id: Option<&GlobalElementId>, inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, request_layout: &mut Self::RequestLayoutState, prepaint: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        let moving = self.own_motion || crate::ui::focus::keyed_focus_in() || prepaint.1.as_ref().is_some_and(|hitbox| pointed_at(hitbox, window));
        moving_while(moving, || Element::paint(&mut self.inner, id, inspector_id, bounds, request_layout, &mut prepaint.0, window, cx));
    }
}

impl IntoElement for Picture {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Styled for Picture {
    fn style(&mut self) -> &mut StyleRefinement {
        Styled::style(&mut self.inner)
    }
}

impl InteractiveElement for Picture {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner.interactivity()
    }
}

impl StatefulInteractiveElement for Picture {}

impl StyledImage for Picture {
    fn image_style(&mut self) -> &mut ImageStyle {
        StyledImage::image_style(&mut self.inner)
    }
}

/// An `img` of a URL drawn in a `width`×`height` box (logical pixels), shrunk to it as it loads. A source that isn't
/// a URL (an embedded asset) is drawn as `img` draws it.
///
/// An animated picture (an avatar, banner, emoji or sticker, as in the source) plays at its own frames' pace
/// (`Frames::now`), every picture shown on the same frame. It carries an id made of its source, under which GPUI keeps
/// its loading state from one frame to the next.
pub fn picture(src: impl Into<SharedString>, width: f32, height: f32, fit: ObjectFit) -> Picture {
    sized_picture(src.into(), width, height, fit, true)
}

/// `picture` for a row of a long list scrolled through (Settings' and a Space's attachments): once out of view, it lets
/// go of its frames and its file's bytes (`forget_unseen`), as a browser lets go of a picture it no longer shows, where
/// one kept stays for when it shows again, within `UNSEEN_KEPT`.
pub fn unkept_picture(src: impl Into<SharedString>, width: f32, height: f32, fit: ObjectFit) -> Picture {
    sized_picture(src.into(), width, height, fit, false)
}

fn sized_picture(src: SharedString, width: f32, height: f32, fit: ObjectFit, kept: bool) -> Picture {
    let id = gpui::ElementId::Name(format!("picture:{}", kept_by(&src)).into());
    if !(src.starts_with("http://") || src.starts_with("https://")) {
        return img(src).object_fit(fit).id(id).into();
    }
    let fit_mode = if matches!(fit, ObjectFit::Cover | ObjectFit::Fill) { Fit::Cover } else { Fit::Contain };
    // Its bytes as `FETCHED` keeps them, which go with it once it's out of view.
    let unkept: Option<SharedString> = (!kept).then(|| kept_by(&src).into_owned().into());
    let load = move |window: &mut Window, cx: &mut App| {
        let scale = window.scale_factor();
        let source = Sized { src: src.clone(), width: (width * scale).ceil().max(1.) as u32, height: (height * scale).ceil().max(1.) as u32, fit: fit_mode };
        let mut out = window.use_asset::<PictureLoader>(&source, cx);
        // A picture kept by its address without the API's signature, which failed at one address (a signature past its
        // day), is asked for again once it comes with another: GPUI keeps a failed load as it keeps a picture.
        if let Some(Err(_)) = &out {
            let key = gpui::hash(&source);
            let again = FAILED_AT.with_borrow_mut(|failed| match failed.get(&key) {
                Some(at) if *at != source.src => {
                    failed.insert(key, source.src.clone());
                    true
                }
                Some(_) => false,
                None => {
                    failed.insert(key, source.src.clone());
                    false
                }
            });
            if again {
                cx.remove_asset::<PictureLoader>(&source);
                out = window.use_asset::<PictureLoader>(&source, cx);
            }
        }
        note_drawn_as::<PictureLoader>(window, &source, &out, unkept.clone(), cx);
        out.map(|r| r.map(|frames| frames.now(window, cx)))
    };
    img(ImageSource::Custom(Arc::new(load))).object_fit(fit).id(id).into()
}

thread_local! {
    /// The address each picture that failed to load was last asked for at.
    static FAILED_AT: std::cell::RefCell<HashMap<u64, SharedString>> = std::cell::RefCell::new(HashMap::new());
}

/// A picture picked on this device (its bytes, as the crop editor holds them) and the box it's drawn in.
#[derive(Clone, Hash)]
pub struct SizedBytes {
    pub image: Arc<gpui::Image>,
    pub width: u32,
    pub height: u32,
    pub fit: Fit,
}

pub enum BytesLoader {}

impl Asset for BytesLoader {
    type Source = SizedBytes;
    type Output = Result<Arc<Frames>, ImageCacheError>;

    fn load(source: Self::Source, _cx: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        async move {
            let frames = bytes_frames(&source.image, source.width, source.height, source.fit)?;
            Ok(Arc::new(Frames::new(frames)?))
        }
    }
}

/// A picture's bytes as frames for its box: an SVG (an activity's image, or its «?») rastered, as the image crate
/// reads none, anything else decoded and shrunk.
fn bytes_frames(image: &gpui::Image, box_w: u32, box_h: u32, fit: Fit) -> anyhow::Result<SmallVec<[Frame; 1]>> {
    if image.format == gpui::ImageFormat::Svg { svg_frames(&image.bytes, box_w, box_h) } else { shrink_frames(&image.bytes, box_w, box_h, fit) }
}

/// `picture` for a picture's bytes. While it's shrunk, nothing shows: drawing the bytes as `img` draws them meanwhile
/// decoded the whole picture at its full size, which GPUI then kept for good (a decrypted photo, 48 MB).
pub fn picture_bytes(image: Arc<gpui::Image>, width: f32, height: f32, fit: ObjectFit) -> Picture {
    let fit_mode = if matches!(fit, ObjectFit::Cover | ObjectFit::Fill) { Fit::Cover } else { Fit::Contain };
    let id = gpui::ElementId::Name(format!("picture-bytes:{}", image.id()).into());
    let load = move |window: &mut Window, cx: &mut App| {
        let scale = window.scale_factor();
        let source = SizedBytes { image: image.clone(), width: (width * scale).ceil().max(1.) as u32, height: (height * scale).ceil().max(1.) as u32, fit: fit_mode };
        let out = window.use_asset::<BytesLoader>(&source, cx);
        note_drawn::<BytesLoader>(window, &source, &out, cx);
        out.map(|r| r.map(|frames| frames.now(window, cx)))
    };
    img(ImageSource::Custom(Arc::new(load))).object_fit(fit).id(id).into()
}

pub enum PosterLoader {}

impl Asset for PosterLoader {
    type Source = Sized;
    type Output = Result<Arc<Frames>, ImageCacheError>;

    fn load(source: Self::Source, cx: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        let client = cx.http_client();
        async move {
            let res = load_poster(&source, client).await;
            if let Err(e) = &res {
                log::warn!("[video] {}'s first picture wasn't drawn: {e}", source.src.split('?').next().unwrap_or(""));
            }
            res
        }
    }
}

/// The largest video file a poster is read from, as media::player reads one to play it.
const POSTER_FILE_MAX: u64 = 64 * 1024 * 1024;

async fn load_poster(source: &Sized, client: std::sync::Arc<dyn gpui::http_client::HttpClient>) -> Result<Arc<Frames>, ImageCacheError> {
    // A conversation's file as this device's core opened it, or a file of the API's kept on disk: both read off the
    // window's and the loaders' threads.
    let src = source.src.clone();
    let local = smol::unblock(move || match crate::e2e::decrypted::bytes_of_src(&src) {
        Some(bytes) => Some(bytes),
        None => read_kept(&src).map(Ok),
    })
    .await;
    let bytes = match local {
        Some(Ok(bytes)) => bytes,
        Some(Err(e)) => return Err(anyhow::anyhow!(e).into()),
        None => {
            let mut response = client.get(source.src.as_ref(), ().into(), true).await.map_err(ImageCacheError::from)?;
            if !response.status().is_success() {
                return Err(anyhow::anyhow!("{} answered {}", source.src.split('?').next().unwrap_or(""), response.status()).into());
            }
            // One byte past the most a play reads tells a longer file, cut there as a play cuts it, and not kept.
            let mut body = Vec::new();
            response.body_mut().take(POSTER_FILE_MAX + 1).read_to_end(&mut body).await?;
            body
        }
    };
    // The file kept on disk for its play (media::player reads it there) when whole, its first picture decoded and
    // shrunk to the box, and the file let go of: a video only shown costs its poster.
    let (src, width, height, cover) = (source.src.clone(), source.width, source.height, source.fit == Fit::Cover);
    let read = smol::unblock(move || {
        let mut bytes = bytes;
        if bytes.len() as u64 > POSTER_FILE_MAX {
            bytes.truncate(POSTER_FILE_MAX as usize);
        } else {
            keep_on_disk(&src, &bytes);
        }
        crate::media::player::poster_of(&bytes)
    })
    .await;
    let (picture, facts) = match read {
        Ok(read) => read,
        Err(e) => {
            // A file no decoder here takes, whatever the box: its play hands it to the system's player. A file that
            // didn't come (the network, an answer that isn't the file) tells nothing of it, and a play tries again.
            crate::media::player::note_facts(&source.src, crate::media::player::Facts { duration: 0., has_audio: false, size: (0, 0), failed: true });
            return Err(anyhow::anyhow!(e).into());
        }
    };
    crate::media::player::note_facts(&source.src, facts);
    let picture = picture.ok_or_else(|| anyhow::anyhow!("no picture of its first 60 decodes"))?;
    let (w, h) = (picture.width, picture.height);
    let buffer = RgbaImage::from_raw(w, h, picture.bgra).ok_or_else(|| anyhow::anyhow!("a picture of {w}x{h} with other pixels"))?;
    let shrunk = smol::unblock(move || picture_shrink::shrink_pixels(buffer, width, height, cover)).await;
    Ok(Arc::new(Frames::new(smallvec::smallvec![Frame::new(shrunk)])?))
}

/// A video's first picture as its poster, decoded at the box it's drawn in (logical pixels) from its file: a picture
/// as any other here, kept, let go of and fetched again from the disk as `picture`'s are (media::player's facts
/// keep what the controls show of it meanwhile).
pub fn poster(url: impl Into<SharedString>, width: f32, height: f32, fit: ObjectFit) -> Picture {
    let src: SharedString = url.into();
    let id = gpui::ElementId::Name(format!("poster:{}", kept_by(&src)).into());
    let fit_mode = if matches!(fit, ObjectFit::Cover | ObjectFit::Fill) { Fit::Cover } else { Fit::Contain };
    let load = move |window: &mut Window, cx: &mut App| {
        let scale = window.scale_factor();
        let source = Sized { src: src.clone(), width: (width * scale).ceil().max(1.) as u32, height: (height * scale).ceil().max(1.) as u32, fit: fit_mode };
        let out = window.use_asset::<PosterLoader>(&source, cx);
        note_drawn::<PosterLoader>(window, &source, &out, cx);
        out.map(|r| r.map(|frames| frames.now(window, cx)))
    };
    img(ImageSource::Custom(Arc::new(load))).object_fit(fit).id(id).into()
}

/// How many bytes of pictures not drawn lately are kept, decoded, for when they show again (a scroll back up, a room
/// opened again); past it, those drawn longest ago go. GPUI 0.2.2 keeps every asset it loads, and every frame drawn in
/// its window's atlas, until it's told to let go: kept so, every picture a session showed stayed in memory, each frame
/// of a GIF twice (decoded, and in the atlas). A picture let go of comes back from the disk (ui::picture_disk) as it's
/// shown again, decoded anew: only this much is kept to spare that.
const UNSEEN_KEPT: usize = 16 * 1024 * 1024;

/// A picture drawn less than this long ago isn't let go, whatever its window's frames say.
const SEEN_LATELY: std::time::Duration = std::time::Duration::from_secs(5);

type Loaded = Option<Result<Arc<Frames>, ImageCacheError>>;

/// A picture `picture` or `picture_bytes` drew: its frames once loaded, where and when it was drawn last, and how to
/// take it out of GPUI's asset cache, or ask for it there without loading it again.
struct Drawn {
    image: Option<Arc<Frames>>,
    bytes: usize,
    window: gpui::WindowId,
    frame: u64,
    at: std::time::Instant,
    /// The views that drew it, each with the frame it did: a cached view (shell::region) shows it while it's on
    /// screen, if that was the view's last drawing.
    views: HashMap<gpui::EntityId, u64>,
    /// For a picture let go of once out of view (`unkept_picture`): its file's bytes as `FETCHED` keeps them, which go
    /// with it.
    unkept: Option<SharedString>,
    remove: Box<dyn Fn(&mut App)>,
    get: Box<dyn Fn(&mut Window, &mut App) -> Loaded>,
}

#[derive(Default)]
struct Kept {
    drawn: HashMap<u64, Drawn>,
    /// Each window's frames so far, counted as its view renders (`forget_unseen`).
    frames: HashMap<gpui::WindowId, u64>,
    /// The frame each cached view (shell::region) last drew in: GPUI reuses that drawing until the view draws again.
    renders: HashMap<gpui::EntityId, u64>,
    /// The cached views each window placed in its last frame.
    placed: HashMap<gpui::WindowId, Vec<gpui::EntityId>>,
    /// What else is let go of once off screen (media::player's videos), by key: where and when each was drawn last.
    shown: HashMap<String, Shown>,
}

/// Where and when something other than a picture was drawn last (`note_shown`), as `Drawn` says it of a picture.
struct Shown {
    window: gpui::WindowId,
    frame: u64,
    at: std::time::Instant,
    views: HashMap<gpui::EntityId, u64>,
}

/// Notes `key` (a video's player) drawn in this frame of its window, by the view being drawn.
pub(crate) fn note_shown(window: &Window, key: &str) {
    let id = window.window_handle().window_id();
    let view = window.current_view();
    KEPT.with_borrow_mut(|kept| {
        let frame = kept.frames.get(&id).copied().unwrap_or(0);
        let shown = kept.shown.entry(key.to_string()).or_insert_with(|| Shown { window: id, frame, at: std::time::Instant::now(), views: HashMap::new() });
        (shown.window, shown.frame, shown.at) = (id, frame, std::time::Instant::now());
        shown.views.insert(view, frame);
    });
}

/// What `note_shown` noted that its window no longer shows, as a picture is unseen (`forget_unseen`), each with when
/// it was drawn last. Called after `forget_unseen`, which counts the frame and what the cached views show.
pub(crate) fn unseen_shown(window: &Window) -> Vec<(String, std::time::Instant)> {
    let id = window.window_handle().window_id();
    KEPT.with_borrow(|kept| {
        let now = kept.frames.get(&id).copied().unwrap_or(0);
        kept.shown.iter().filter(|(_, s)| s.window == id && now > s.frame + 1 && s.at.elapsed() >= SEEN_LATELY).map(|(k, s)| (k.clone(), s.at)).collect()
    })
}

/// What `note_shown` noted that's no longer followed (a player gone).
pub(crate) fn forget_shown(keys: &[String]) {
    KEPT.with_borrow_mut(|kept| {
        for key in keys {
            kept.shown.remove(key);
        }
    });
}

thread_local! {
    static KEPT: std::cell::RefCell<Kept> = std::cell::RefCell::new(Kept::default());
    /// The pictures still loading, each with every view that drew it meanwhile (`note_drawn`).
    static LOADING: std::cell::RefCell<std::collections::HashSet<(u64, gpui::EntityId)>> = std::cell::RefCell::new(Default::default());
}

/// Which of the pictures not drawn lately go, by when each was drawn last and its bytes: those drawn longest ago, until
/// what stays fits in `budget`.
pub(crate) fn over_budget<K>(mut idle: Vec<(K, std::time::Instant, usize)>, budget: usize) -> Vec<K> {
    let mut total: usize = idle.iter().map(|(_, _, b)| b).sum();
    idle.sort_by_key(|(_, at, _)| *at);
    let mut gone = vec![];
    for (key, _, bytes) in idle {
        if total <= budget {
            break;
        }
        total -= bytes;
        gone.push(key);
    }
    gone
}

/// Which of the pictures not drawn lately go (`forget_unseen`), each with when it was drawn last, its bytes and whether
/// it's kept: every one let go of once out of view (`unkept_picture`), and those kept past `budget` (`over_budget`).
pub(crate) fn going<K>(idle: Vec<(K, std::time::Instant, usize, bool)>, budget: usize) -> Vec<K> {
    let (kept, unkept): (Vec<_>, Vec<_>) = idle.into_iter().partition(|(_, _, _, kept)| *kept);
    let mut gone: Vec<K> = unkept.into_iter().map(|(key, ..)| key).collect();
    gone.extend(over_budget(kept.into_iter().map(|(key, at, bytes, _)| (key, at, bytes)).collect(), budget));
    gone
}

/// Notes a picture drawn in this frame of its window, and while it loads, tells the view that drew it once it's in.
pub(crate) fn note_drawn<A>(window: &mut Window, source: &A::Source, out: &Loaded, cx: &mut App)
where
    A: Asset<Output = Result<Arc<Frames>, ImageCacheError>>,
    A::Source: 'static,
{
    note_drawn_as::<A>(window, source, out, None, cx);
}

/// `note_drawn` for a picture let go of once out of view, if `unkept` names its bytes (`unkept_picture`). Drawn kept
/// anywhere, it's kept.
fn note_drawn_as<A>(window: &mut Window, source: &A::Source, out: &Loaded, unkept: Option<SharedString>, cx: &mut App)
where
    A: Asset<Output = Result<Arc<Frames>, ImageCacheError>>,
    A::Source: 'static,
{
    let key = gpui::hash(&(std::any::TypeId::of::<A>(), source));
    let id = window.window_handle().window_id();
    KEPT.with_borrow_mut(|kept| {
        let frame = kept.frames.get(&id).copied().unwrap_or(0);
        let drawn = kept.drawn.entry(key).or_insert_with(|| {
            let (a, b) = (source.clone(), source.clone());
            Drawn {
                image: None,
                bytes: 0,
                window: id,
                frame,
                at: std::time::Instant::now(),
                views: HashMap::new(),
                unkept: unkept.clone(),
                remove: Box::new(move |cx: &mut App| cx.remove_asset::<A>(&a)),
                get: Box::new(move |window: &mut Window, cx: &mut App| window.get_asset::<A>(&b, cx)),
            }
        });
        (drawn.window, drawn.frame, drawn.at) = (id, frame, std::time::Instant::now());
        if unkept.is_none() {
            drawn.unkept = None;
        }
        drawn.views.insert(window.current_view(), frame);
        if drawn.image.is_none() {
            if let Some(Ok(frames)) = out {
                drawn.bytes = frames.bytes();
                drawn.image = Some(frames.clone());
            }
        }
    });
    // GPUI tells only the view that asked for a picture first that it's in (`Window::use_asset`). That drew the whole
    // window again while the app's view drew everything; a part of the window GPUI keeps (shell::region) that drew the
    // picture as it loaded would show it loading until it drew again for something else.
    if out.is_none() {
        let view = window.current_view();
        if LOADING.with_borrow_mut(|l| l.insert((key, view))) {
            let (task, _) = cx.fetch_asset::<A>(source);
            window
                .spawn(cx, async move |cx| {
                    // Loaded or failed alike: the view draws it as it is now.
                    task.await.ok();
                    LOADING.with_borrow_mut(|l| l.remove(&(key, view)));
                    cx.on_next_frame(move |_, cx| cx.notify(view));
                })
                .detach();
        }
    }
}

/// Notes a cached view (shell::region) drawing again, in its window's frame: the pictures it drew before and doesn't
/// now are no longer shown by it.
pub(crate) fn note_render(window: &Window) {
    let id = window.window_handle().window_id();
    let view = window.current_view();
    KEPT.with_borrow_mut(|kept| {
        let frame = kept.frames.get(&id).copied().unwrap_or(0);
        kept.renders.insert(view, frame);
    });
}

/// The cached views a window placed in the frame it drew: GPUI shows what each drew last, its pictures among them.
pub(crate) fn note_placed(window: &Window, views: &[gpui::EntityId]) {
    let id = window.window_handle().window_id();
    KEPT.with_borrow_mut(|kept| {
        kept.placed.insert(id, views.to_vec());
    });
}

/// A cached view that's gone.
pub(crate) fn forget_view(view: gpui::EntityId) {
    KEPT.with_borrow_mut(|kept| {
        kept.renders.remove(&view);
    });
}

/// Whether a picture is on screen in a cached view GPUI reuses: one whose last drawing (`renders`) drew it, placed in
/// its window's last frame. What `views` holds of drawings older than a view's last goes.
fn shown_by_views(views: &mut HashMap<gpui::EntityId, u64>, renders: &HashMap<gpui::EntityId, u64>, placed: &[gpui::EntityId]) -> bool {
    views.retain(|v, f| renders.get(v) == Some(f));
    views.keys().any(|v| placed.contains(v))
}

/// Lets go of the pictures not drawn lately once they pass `UNSEEN_KEPT`, those drawn longest ago first, and of those
/// let go of once out of view (`unkept_picture`) with their bytes, whatever the budget: out of GPUI's asset cache, and
/// their frames out of every window's atlas. A picture its window drew in its last frame, or that was drawn less than
/// `SEEN_LATELY` ago, stays. Called as each window's view renders, before anything is drawn.
pub fn forget_unseen(window: &mut Window, cx: &mut App) {
    crate::memory::note_activity();
    let id = window.window_handle().window_id();
    let (gone, waiting): (Vec<Drawn>, bool) = KEPT.with_borrow_mut(|kept| {
        *kept.frames.entry(id).or_insert(0) += 1;
        // A cached view still on screen shows what it drew last without drawing it again: the pictures of its last
        // drawing are seen with this frame, as if drawn in it.
        let now = kept.frames[&id];
        let placed = kept.placed.get(&id).cloned().unwrap_or_default();
        let renders = &kept.renders;
        for d in kept.drawn.values_mut().filter(|d| d.window == id) {
            if shown_by_views(&mut d.views, renders, &placed) {
                (d.frame, d.at) = (now, std::time::Instant::now());
            }
        }
        for s in kept.shown.values_mut().filter(|s| s.window == id) {
            if shown_by_views(&mut s.views, renders, &placed) {
                (s.frame, s.at) = (now, std::time::Instant::now());
            }
        }
        // The pictures still loading when last drawn, once they're in; one that failed stays as GPUI keeps it.
        let mut failed = vec![];
        for (key, d) in kept.drawn.iter_mut().filter(|(_, d)| d.image.is_none() && d.window == id) {
            match (d.get)(window, cx) {
                Some(Ok(frames)) => {
                    d.bytes = frames.bytes();
                    d.image = Some(frames);
                }
                Some(Err(_)) => failed.push(*key),
                None => {}
            }
        }
        for key in failed {
            kept.drawn.remove(&key);
        }
        let frames = &kept.frames;
        let unseen = |d: &Drawn| frames.get(&d.window).copied().unwrap_or(0) > d.frame + 1 && d.at.elapsed() >= SEEN_LATELY;
        let idle: Vec<(u64, std::time::Instant, usize, bool)> = kept.drawn.iter().filter(|(_, d)| d.image.is_some() && unseen(d)).map(|(k, d)| (*k, d.at, d.bytes, d.unkept.is_none())).collect();
        let gone = going(idle, UNSEEN_KEPT).into_iter().filter_map(|key| kept.drawn.remove(&key)).collect();
        (gone, kept.drawn.values().any(|d| d.window == id && d.unkept.is_some()))
    });
    if waiting {
        look_again(window, cx);
    }
    if gone.is_empty() {
        return;
    }
    for d in gone {
        if let Some(src) = &d.unkept {
            forget_bytes(src);
        }
        (d.remove)(cx);
        for image in d.image.iter().flat_map(|f| f.images().iter()) {
            cx.drop_image(image.clone(), Some(window));
        }
    }
    // The allocator keeps what's freed for the next allocation, so the frames let go of stayed in the process's memory
    // as far as the system saw: give the free pages back.
    crate::memory::trim();
}

thread_local! {
    /// The windows a look at their pictures let go of once out of view is on its way to (`look_again`).
    static LOOKS: std::cell::RefCell<std::collections::HashSet<gpui::WindowId>> = std::cell::RefCell::new(Default::default());
}

/// Draws the window again once its pictures let go of once out of view may go, if its last frame didn't draw one of
/// them: only a frame lets them go (`forget_unseen`), and a window left alone, Settings just closed, draws none.
fn look_again(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    if !LOOKS.with_borrow_mut(|l| l.insert(id)) {
        return;
    }
    let view = window.current_view();
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(SEEN_LATELY + std::time::Duration::from_millis(100)).await;
            LOOKS.with_borrow_mut(|l| l.remove(&id));
            let left = KEPT.with_borrow(|kept| {
                let now = kept.frames.get(&id).copied().unwrap_or(0);
                kept.drawn.values().any(|d| d.window == id && d.unkept.is_some() && d.frame < now)
            });
            if left {
                if let Err(e) = cx.update(|_, cx| cx.notify(view)) {
                    log::debug!("[picture] a window to look at again is gone: {e}");
                }
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cached_view_shows_the_pictures_of_its_last_drawing() {
        let (part, other, app) = (gpui::EntityId::from(1), gpui::EntityId::from(2), gpui::EntityId::from(3));
        // Drawn by the part at frame 5, the part's last drawing, the part placed: still on screen.
        let renders = HashMap::from([(part, 5), (other, 9)]);
        let mut views = HashMap::from([(part, 5)]);
        assert!(shown_by_views(&mut views, &renders, &[part, other]));
        // The part not placed in the last frame (its pane closed): not shown, though its drawing is kept for when it is.
        assert!(!shown_by_views(&mut views, &renders, &[other]));
        assert_eq!(views.len(), 1);
        // The part drew again since without it: that's no longer the part's drawing.
        let mut views = HashMap::from([(part, 4), (other, 9)]);
        assert!(shown_by_views(&mut views, &renders, &[part, other]));
        assert_eq!(views, HashMap::from([(other, 9)]));
        assert!(!shown_by_views(&mut views, &renders, &[part]));
        // A view that isn't a cached one (the app's, which draws every frame) and a part that's gone hold nothing.
        let mut views = HashMap::from([(app, 5), (gpui::EntityId::from(4), 5)]);
        assert!(!shown_by_views(&mut views, &renders, &[part, other]));
        assert!(views.is_empty());
    }

    #[test]
    fn a_cover_keeps_the_larger_ratio() {
        // A 1024 square avatar in a 32 px circle.
        assert_eq!(shrunk_size(1024, 1024, 32, 32, Fit::Cover), (32, 32));
        // A 600×240 banner covering a 224×40 row: the width decides.
        assert_eq!(shrunk_size(600, 240, 224, 40, Fit::Cover), (224, 90));
        // Contained in a square, the long side fits.
        assert_eq!(shrunk_size(600, 240, 100, 100, Fit::Contain), (100, 40));
    }

    #[test]
    fn a_small_picture_stays_as_it_is() {
        assert_eq!(shrunk_size(16, 16, 32, 32, Fit::Cover), (16, 16));
        assert_eq!(shrunk_size(600, 240, 1200, 40, Fit::Cover), (600, 240));
    }

    #[test]
    fn frames_shrink_and_turn_bgra() {
        let mut png = Vec::new();
        let red = RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255]));
        image::codecs::png::PngEncoder::new(&mut png).write_image(&red, 64, 64, image::ExtendedColorType::Rgba8).unwrap();
        let frames = shrink_frames(&png, 16, 16, Fit::Cover).unwrap();
        let buf = frames[0].buffer();
        assert_eq!(buf.dimensions(), (16, 16));
        // Red in BGRA: blue's place holds 255.
        assert_eq!(buf.get_pixel(8, 8).0, [0, 0, 255, 255]);
    }

    #[test]
    fn an_activitys_svg_image_is_drawn() {
        use base64::Engine as _;
        // The VS Code extension's image for a terminal, material-icon-theme's `console` as it sends it (the gateway's
        // vscode_icons_test.go).
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="#ff7043" d="M2 2a1 1 0 0 0-1 1v10c0 .554.446 1 1 1h12c.554 0 1-.446 1-1V3a1 1 0 0 0-1-1zm0 3h12v8H2zm1 2 2 2-2 2 1 1 3-3-3-3zm5 3.5V12h5v-1.5z"/></svg>"##;
        let uri = format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg));
        let image = crate::activity::image_of(Some(uri.as_str()), false).unwrap();
        let frames = bytes_frames(&image, 18, 18, Fit::Contain).unwrap();
        let buf = frames[0].buffer();
        assert_eq!(buf.dimensions(), (18, 18));
        // Its title bar's orange, in BGRA.
        assert_eq!(buf.get_pixel(9, 4).0, [0x43, 0x70, 0xff, 255]);
    }

    #[test]
    fn an_activity_without_a_large_image_shows_its_question_mark() {
        // activity.rs' FALLBACK_SVG: a grey square whose «?» is text, drawn in the interface's face.
        let image = crate::activity::image_of(None, true).unwrap();
        let frames = bytes_frames(&image, 65, 65, Fit::Cover).unwrap();
        let buf = frames[0].buffer();
        assert_eq!(buf.get_pixel(4, 32).0, [0x55, 0x55, 0x55, 255]);
        let glyph = buf.pixels().filter(|p| p.0 == [0x99, 0x99, 0x99, 255]).count();
        assert!(glyph > 20, "the «?» drew {glyph} pixels");
    }

    use image::ImageEncoder;

    #[test]
    fn the_apis_signature_isnt_part_of_a_pictures_address() {
        let api = api_host();
        let a = format!("{api}/attachments/0193?exp=1700000000&sig=abc");
        let b = format!("{api}/attachments/0193?exp=1700000099&sig=def");
        assert_eq!(kept_by(&a), kept_by(&b));
        assert_eq!(kept_by(&a), format!("{api}/attachments/0193"));
        // What else the query says stays: a video's address, a sticker's version.
        assert_eq!(kept_by(&format!("{api}/api/proxy/video?exp=1&sig=x&url=https%3A%2F%2Fv.example%2Fa.mp4")), format!("{api}/api/proxy/video?url=https%3A%2F%2Fv.example%2Fa.mp4"));
        assert_eq!(kept_by(&format!("{api}/stickers/ghost/wave/dark.webp?v=3")), format!("{api}/stickers/ghost/wave/dark.webp?v=3"));
        // Another host's address is its own, whatever its query says.
        assert_eq!(kept_by("https://img.example/a.png?sig=1&exp=2"), "https://img.example/a.png?sig=1&exp=2");
        // A part that only starts like one of them isn't one.
        assert_eq!(kept_by(&format!("{api}/a?expires=1&sigma=2")), format!("{api}/a?expires=1&sigma=2"));
    }

    #[test]
    fn one_file_signed_twice_is_one_picture() {
        use std::hash::{BuildHasher, RandomState};
        let api = api_host();
        let at = |src: String| Sized { src: src.into(), width: 32, height: 32, fit: Fit::Cover };
        let (a, b) = (at(format!("{api}/attachments/1?exp=1&sig=a")), at(format!("{api}/attachments/1?exp=2&sig=b")));
        assert_eq!(a, b);
        let h = RandomState::new();
        assert_eq!(h.hash_one(&a), h.hash_one(&b));
        // Another size, or another file, is another picture.
        assert_ne!(a, Sized { width: 64, ..b.clone() });
        assert_ne!(a, at(format!("{api}/attachments/2?exp=1&sig=a")));
    }

    fn frames_of(delays_ms: &[u16]) -> Frames {
        let frames: SmallVec<[Frame; 1]> = delays_ms
            .iter()
            .map(|d| Frame::from_parts(RgbaImage::new(2, 2), 0, 0, image::Delay::from_numer_denom_ms(u32::from(*d), 1)))
            .collect();
        Frames::new(frames).unwrap()
    }

    /// With motion reduced (#399) a picture keeps its first frame, and asks for no frame after it, but where what
    /// holds it lets it move (the pointer on it, the keyboard's focus in it, the message box's); while motion isn't
    /// reduced it plays as ever. The innermost holder says.
    #[test]
    fn with_motion_reduced_a_picture_keeps_its_first_frame_unless_its_holder_lets_it_move() {
        let f = frames_of(&[100, 200, 300]);
        assert_eq!(f.shown_at(150, true), f.on_ticks(150));
        assert_eq!(f.shown_at(150, true).0, 1);
        assert_eq!(f.shown_at(150, false), (0, None));
        assert!(moves(false, None) && moves(false, Some(false)));
        assert!(!moves(true, None) && !moves(true, Some(false)) && moves(true, Some(true)));
        assert_eq!(held(), None);
        let inner = moving_while(true, || (held(), moving_while(false, held), held()));
        assert_eq!(inner, (Some(true), Some(false), Some(true)));
        assert_eq!(held(), None);
    }

    #[test]
    fn an_animated_picture_shows_each_frame_for_its_delay() {
        let f = frames_of(&[100, 50, 200]);
        assert_eq!(f.images().len(), 3);
        assert_eq!(f.due(0), (0, 100));
        assert_eq!(f.due(99), (0, 1));
        assert_eq!(f.due(100), (1, 50));
        assert_eq!(f.due(160), (2, 190));
        // Round and round: 350 ms a turn.
        assert_eq!(f.due(350 + 120), (1, 30));
        // A still draws no next frame.
        assert_eq!(frames_of(&[0]).due(12345), (0, 0));
    }

    #[test]
    fn animated_pictures_change_frames_on_the_same_ticks() {
        let f = frames_of(&[100, 50, 200]);
        // Within a tick, the frame of the tick's start; the next one on the first tick it's due by.
        assert_eq!(f.on_ticks(0), (0, Some(100)));
        assert_eq!(f.on_ticks(99), (0, Some(100)));
        assert_eq!(f.on_ticks(120), (1, Some(150)));
        assert_eq!(f.on_ticks(160), (2, Some(350)));
        // A frame due between ticks waits for the next one.
        let g = frames_of(&[30, 70]);
        assert_eq!(g.on_ticks(0), (0, Some(50)));
        assert_eq!(g.on_ticks(55), (1, Some(100)));
        assert_eq!(g.on_ticks(100), (0, Some(150)));
        // A still asks for none.
        assert_eq!(frames_of(&[0]).on_ticks(12345), (0, None));
        // Pictures of any delays wake their window on the same ticks: in a second, 20 draws at most for all of them.
        let pictures = [frames_of(&[100, 50, 200]), frames_of(&[30, 70]), frames_of(&[40; 10]), frames_of(&[70, 90, 110]), frames_of(&[20; 5])];
        let mut wakes = std::collections::BTreeSet::new();
        for ms in 0..1000 {
            for p in &pictures {
                let next = p.on_ticks(ms).1.unwrap();
                assert_eq!(next % TICK_MS, 0);
                assert!(next > ms);
                wakes.insert(next);
            }
        }
        assert_eq!(wakes.range(..=1000).count(), 20);
    }

    #[test]
    fn the_atlas_keeps_an_animated_pictures_two_last_frames() {
        let mut recent = SmallVec::new();
        // The same frame drawn again lets nothing go.
        assert_eq!(shown(&mut recent, 0), None);
        assert_eq!(shown(&mut recent, 0), None);
        assert_eq!(shown(&mut recent, 1), None);
        // A third frame lets the first go: the frame before last may still be on the GPU, so it stays.
        assert_eq!(shown(&mut recent, 2), Some(0));
        assert_eq!(shown(&mut recent, 3), Some(1));
        assert_eq!(recent.as_slice(), &[2, 3]);
        // A frame still in the atlas, drawn again, lets nothing go.
        assert_eq!(shown(&mut recent, 2), None);
        assert_eq!(recent.as_slice(), &[3, 2]);
        // Two frames taking turns stay in the atlas.
        let mut two = SmallVec::new();
        for f in [0, 1, 0, 1, 0] {
            assert_eq!(shown(&mut two, f), None);
        }
    }

    #[test]
    fn delays_of_10_ms_or_less_play_as_a_browser_plays_them() {
        let f = frames_of(&[0, 10, 20]);
        assert_eq!(f.delays.as_slice(), &[100, 100, 20]);
        assert!(Frames::new(SmallVec::new()).is_err());
    }

    #[test]
    fn the_pictures_drawn_longest_ago_go_first_until_the_rest_fits() {
        let now = std::time::Instant::now();
        let ago = |s: u64| now - std::time::Duration::from_secs(s);
        let idle = vec![(1, ago(10), 40), (2, ago(30), 40), (3, ago(20), 40)];
        // 120 bytes in a budget of 50: the oldest two go, the one drawn last stays.
        assert_eq!(over_budget(idle.clone(), 50), vec![2, 3]);
        // Within the budget, nothing goes.
        assert!(over_budget(idle.clone(), 120).is_empty());
        assert_eq!(over_budget(idle, 0), vec![2, 3, 1]);
    }

    #[test]
    fn a_picture_let_go_of_once_out_of_view_goes_whatever_the_budget() {
        let now = std::time::Instant::now();
        let ago = |s: u64| now - std::time::Duration::from_secs(s);
        // Kept, two pictures fit the budget and stay; the one let go of once out of view goes all the same.
        let idle = vec![(1, ago(10), 40, true), (2, ago(30), 40, false), (3, ago(20), 40, true)];
        assert_eq!(going(idle.clone(), 1000), vec![2]);
        // Past the budget, the kept one drawn longest ago goes too, the other's bytes fitting it.
        assert_eq!(going(idle, 50), vec![2, 3]);
    }

    #[test]
    fn a_pictures_bytes_go_with_it() {
        let (gone, other): (SharedString, SharedString) = ("https://img.example/gone.png".into(), "https://img.example/stays.png".into());
        keep_in_memory(gone.clone(), Arc::new(vec![0; 100]));
        keep_in_memory(other.clone(), Arc::new(vec![1; 100]));
        assert!(is_fetched(&gone) && is_fetched(&other));
        forget_bytes(&gone);
        assert!(!is_fetched(&gone) && is_fetched(&other));
        assert!(!FETCHED.lock().unwrap().order.contains(&gone));
    }

    #[test]
    fn a_window_looks_again_at_its_pictures_let_go_of_once_out_of_view() {
        let src = include_str!("picture.rs").replace("\r\n", "\n");
        let forget = &src[src.find("pub fn forget_unseen").unwrap()..src.find("thread_local! {\n    /// The windows a look").unwrap()];
        // Their bytes go with them, and while one is drawn or waits to go, its window looks again a moment later.
        assert!(forget.contains("forget_bytes(src);"));
        assert!(forget.contains("look_again(window, cx);"));
        assert!(src.contains("timer(SEEN_LATELY + std::time::Duration::from_millis(100))"));
    }
}
