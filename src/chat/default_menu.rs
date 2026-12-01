//! DefaultContextMenu and lib/default-menu.ts: Duvet's own right-click menu where nothing of the app draws one (#423).
//! A menu of the app's own (a message's, a member's) takes the right-click first; this one gets what they leave, as
//! MessageList's pickMenu leaves links, pictures and videos to it: a link's Open link and Copy link, a picture's Open
//! image, Copy image and Copy image link, a video's Open video and Copy video link. A picture's menu starts with what
//! its click does (View, Send), and a sticker's has its name and its Space (#445).
//!
//! The selected text's group (Copy, Quote in reply, Search Duvet) waits for text selection in messages, which the port
//! doesn't have yet.
use std::io::Read as _;

use gpui::{AnyElement, App, AppContext as _, ClipboardItem, Context, Pixels, Point, SharedString, Window};

use crate::i18n::t;
use crate::shell::AppView;
use crate::ui;

/// What a picture's click does, which its menu offers first (#445): View, Duvet's viewer, for a message's picture or
/// sticker (its address, its name, its size where it's known); Send, for a GIF in the picker (its link).
#[derive(Clone, Debug, PartialEq)]
pub enum Lead {
    View { src: String, alt: String, size: Option<(f32, f32)> },
    Send(String),
}

/// The picture or the video a right-click is on: from the network, or a conversation's this device decrypted
/// (`decrypted`, its `sealed:` source).
#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub video: bool,
    pub src: String,
    pub decrypted: bool,
}

/// MenuTarget: what a right-click is on, as the views hand it: the link it's in, the picture or video, what the
/// picture's click does, and the sticker it is (its name, and its Space while the user is in it).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuTarget {
    pub link: Option<String>,
    pub media: Option<Media>,
    pub lead: Option<Lead>,
    pub sticker: Option<(String, Option<String>)>,
}

/// One of the menu's items, and what it acts on.
#[derive(Clone, Debug, PartialEq)]
pub enum DefaultItem {
    Lead(Lead),
    /// A sticker's name, and its Space.
    CopyName(String),
    OpenSpace(String),
    OpenLink(String),
    CopyLink(String),
    /// A picture's (false) or a video's (true) address.
    OpenMedia(bool, String),
    CopyImage(String),
    CopyMediaLink(bool, String),
}

/// defaultMenuOf: what the picture's click does (View, Send), the sticker's own (Copy its name, Open its Space), the
/// link's group, then the picture's or the video's; None where there's nothing to act on. A decrypted file is the app's
/// own, which nothing opens or hands out (Review Focus 6): a picture can be copied, as bytes, and nothing else.
pub fn default_menu_of(target: &MenuTarget) -> Option<Vec<Vec<DefaultItem>>> {
    let mut groups = vec![];
    let media = target.media.as_ref().filter(|m| m.decrypted || is_web(&m.src));
    if let (Some(lead), Some(_)) = (&target.lead, media) {
        groups.push(vec![DefaultItem::Lead(lead.clone())]);
    }
    if let Some((name, space)) = &target.sticker {
        let mut group = vec![DefaultItem::CopyName(name.clone())];
        if let Some(space) = space {
            group.push(DefaultItem::OpenSpace(space.clone()));
        }
        groups.push(group);
    }
    if let Some(href) = target.link.as_deref().filter(|h| is_web(h) || h.starts_with("mailto:")) {
        groups.push(vec![DefaultItem::OpenLink(href.to_string()), DefaultItem::CopyLink(href.to_string())]);
    }
    match media {
        Some(m) if m.decrypted => {
            if !m.video {
                groups.push(vec![DefaultItem::CopyImage(m.src.clone())]);
            }
        }
        Some(m) => {
            let mut group = vec![DefaultItem::OpenMedia(m.video, m.src.clone())];
            if !m.video {
                group.push(DefaultItem::CopyImage(m.src.clone()));
            }
            group.push(DefaultItem::CopyMediaLink(m.video, m.src.clone()));
            groups.push(group);
        }
        None => {}
    }
    (!groups.is_empty()).then_some(groups)
}

/// isMenuKey: Shift+F10 or the context-menu key, without Alt, Control or the platform's key.
pub fn is_menu_key(k: &gpui::Keystroke) -> bool {
    let m = &k.modifiers;
    !m.alt && !m.control && !m.platform && (k.key == "menu" || (k.key == "f10" && m.shift))
}

/// keyMenuPoint: where a menu the keyboard opens for an element goes: at its bottom left, kept inside the window.
pub fn key_menu_point(bounds: gpui::Bounds<Pixels>, view: gpui::Size<Pixels>) -> Point<Pixels> {
    let clamp = |v: f32, max: f32| v.max(0.).min(max.max(0.));
    gpui::point(gpui::px(clamp(f32::from(bounds.origin.x), f32::from(view.width) - 1.)), gpui::px(clamp(f32::from(bounds.bottom()), f32::from(view.height) - 1.)))
}

fn is_web(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

fn label_of(item: &DefaultItem, spaces: &[crate::model::Space]) -> String {
    t(match item {
        DefaultItem::Lead(Lead::View { .. }) => "shell_menu_view",
        DefaultItem::Lead(Lead::Send(_)) => "chat_send",
        DefaultItem::CopyName(_) => "shell_menu_copy",
        DefaultItem::OpenSpace(id) => {
            let name = spaces.iter().find(|s| &s.id == id).map(|s| s.name.clone()).unwrap_or_else(|| t("chat_search_space_unknown"));
            return crate::i18n::tv("shell_menu_open_space", &[("name", name.into())]);
        }
        DefaultItem::OpenLink(_) => "shell_menu_open_link",
        DefaultItem::CopyLink(_) => "shell_menu_copy_link",
        DefaultItem::OpenMedia(false, _) => "shell_menu_open_image",
        DefaultItem::OpenMedia(true, _) => "shell_menu_open_video",
        DefaultItem::CopyImage(_) => "shell_menu_copy_image",
        DefaultItem::CopyMediaLink(false, _) => "shell_menu_copy_image_link",
        DefaultItem::CopyMediaLink(true, _) => "shell_menu_copy_video_link",
    })
}

fn icon_of(item: &DefaultItem) -> &'static str {
    match item {
        DefaultItem::Lead(Lead::View { .. }) => "maximize-2",
        DefaultItem::Lead(Lead::Send(_)) => "send-horizontal",
        DefaultItem::CopyName(_) => "copy",
        DefaultItem::OpenSpace(_) => "arrow-up-right",
        DefaultItem::OpenLink(_) | DefaultItem::OpenMedia(..) => "external-link",
        DefaultItem::CopyLink(_) | DefaultItem::CopyMediaLink(..) => "link",
        DefaultItem::CopyImage(_) => "image",
    }
}

/// A picture's bytes as a PNG, as the clipboard takes a copied picture (pngBlob): a PNG as it is.
pub fn png_of(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(bytes.to_vec());
    }
    let picture = image::load_from_memory(bytes).ok()?;
    let mut png = Vec::new();
    picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(png)
}

/// The menu open: where, and its groups.
pub struct DefaultMenu {
    pub at: Point<Pixels>,
    pub groups: Vec<Vec<DefaultItem>>,
}

/// A right-click handler that opens the menu of what `target` says it's on, at the pointer, before the message's own
/// menu (which it stops); with nothing to act on, the right-click goes on.
pub fn target_menu(entity: gpui::WeakEntity<AppView>, target: MenuTarget) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    move |ev, _, cx| {
        let Some(groups) = default_menu_of(&target) else { return };
        cx.stop_propagation();
        let at = ev.position;
        let _ = entity.update(cx, |this, cx| this.open_default_menu(at, groups, cx));
    }
}

/// The menu of a picture (false) or a video (true) from the network, at the pointer.
pub fn media_menu(entity: gpui::WeakEntity<AppView>, video: bool, src: String) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    target_menu(entity, MenuTarget { media: Some(Media { video, src, decrypted: false }), ..Default::default() })
}

/// The menu of a link, at the pointer.
pub fn link_target_menu(entity: gpui::WeakEntity<AppView>, href: String) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    target_menu(entity, MenuTarget { link: Some(href), ..Default::default() })
}

/// The menu of a link in a text (the text's own right-click, Names::on_menu), at the pointer; nothing else of the
/// text has a menu where this handles its right-clicks (a bio's).
pub fn link_menu(entity: gpui::WeakEntity<AppView>) -> crate::chat::markdown::OnClick {
    std::rc::Rc::new(move |target, at, _, cx| {
        let crate::chat::markdown::Target::Link(href) = target else { return };
        let Some(groups) = default_menu_of(&MenuTarget { link: Some(href.clone()), ..Default::default() }) else { return };
        cx.stop_propagation();
        let _ = entity.update(cx, |this, cx| this.open_default_menu(at, groups, cx));
    })
}

impl AppView {
    pub(crate) fn open_default_menu(&mut self, at: Point<Pixels>, groups: Vec<Vec<DefaultItem>>, cx: &mut Context<Self>) {
        self.message_menu = None;
        self.member_menu = None;
        self.context_menu = None;
        self.sidebar_menu = None;
        self.default_menu = Some(DefaultMenu { at, groups });
        cx.notify();
    }

    fn act_default(&mut self, item: DefaultItem, window: &mut Window, cx: &mut Context<Self>) {
        self.default_menu = None;
        match item {
            // What the picture's click does: the viewer, or the GIF's pick.
            DefaultItem::Lead(Lead::View { src, alt, size }) => self.open_preview(src, alt, size, cx),
            DefaultItem::Lead(Lead::Send(url)) => self.pick_gif(url, window, cx),
            DefaultItem::CopyName(name) => cx.write_to_clipboard(ClipboardItem::new_string(name)),
            DefaultItem::OpenSpace(space) => self.open_place(&space, None, crate::shell::pane::OpenHow::Here, cx),
            DefaultItem::OpenLink(href) | DefaultItem::OpenMedia(_, href) => cx.open_url(&href),
            DefaultItem::CopyLink(href) | DefaultItem::CopyMediaLink(_, href) => cx.write_to_clipboard(ClipboardItem::new_string(href)),
            DefaultItem::CopyImage(src) => self.copy_image(src, cx),
        }
        cx.notify();
    }

    /// copyImage: the picture's bytes, made a PNG, on the clipboard; a failure says so. A decrypted picture's bytes are
    /// this device's own (its `sealed:` source).
    fn copy_image(&mut self, src: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let png = cx
                .background_spawn(async move {
                    if let Some(bytes) = crate::e2e::decrypted::bytes_of_src(&src) {
                        return png_of(&bytes.ok()?);
                    }
                    let mut bytes = Vec::new();
                    let res = ureq::get(&src).timeout(std::time::Duration::from_secs(20)).call().ok()?;
                    res.into_reader().take(32 * 1024 * 1024).read_to_end(&mut bytes).ok()?;
                    png_of(&bytes)
                })
                .await;
            let _ = this.update(cx, |this, cx| match png {
                Some(png) => cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::from_bytes(gpui::ImageFormat::Png, png))),
                None => this.toast(t("shell_copy_image_failed"), crate::ui::toast::Kind::Error, cx),
            });
        })
        .detach();
    }

    pub(crate) fn default_menu_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.default_menu.as_ref()?;
        let spaces = crate::store::store(cx).read(cx).state.spaces.clone();
        let mut items = vec![];
        for (i, group) in menu.groups.iter().enumerate() {
            if i > 0 {
                items.push(ui::menu::menu_separator(cx));
            }
            for (j, item) in group.iter().enumerate() {
                let it = item.clone();
                items.push(ui::menu::menu_item(SharedString::from(format!("default-{i}-{j}")), Some(icon_of(item)), label_of(item, &spaces), None, false, false, cx.listener(move |this, _, window, cx| this.act_default(it.clone(), window, cx)), cx));
            }
        }
        let view = cx.entity().downgrade();
        let panel = ui::menu::menu_panel(
            menu.at,
            gpui::Corner::TopLeft,
            items,
            move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.default_menu = None;
                    cx.notify();
                });
            },
            cx,
        );
        Some(gpui::IntoElement::into_any_element(panel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(link: Option<&str>, media: Option<(bool, &str)>) -> Option<Vec<Vec<DefaultItem>>> {
        default_menu_of(&MenuTarget { link: link.map(str::to_string), media: media.map(|(video, src)| Media { video, src: src.into(), decrypted: false }), ..Default::default() })
    }

    #[test]
    fn a_link_and_a_picture_get_their_groups() {
        let link = "https://duvet.chat/docs";
        assert_eq!(of(Some(link), None), Some(vec![vec![DefaultItem::OpenLink(link.into()), DefaultItem::CopyLink(link.into())]]));
        let pic = "https://cdn.example/a.png";
        assert_eq!(of(None, Some((false, pic))), Some(vec![vec![DefaultItem::OpenMedia(false, pic.into()), DefaultItem::CopyImage(pic.into()), DefaultItem::CopyMediaLink(false, pic.into())]]));
        // A video has no Copy video.
        assert_eq!(of(None, Some((true, pic))).unwrap()[0].len(), 2);
        // A picture in a link: both groups.
        assert_eq!(of(Some(link), Some((false, pic))).unwrap().len(), 2);
    }

    #[test]
    fn nothing_to_act_on_opens_nothing() {
        assert_eq!(of(None, None), None);
        assert_eq!(of(Some("duvet://x"), Some((false, "data:image/png;base64,AA"))), None);
        assert!(of(Some("mailto:a@b.example"), None).is_some());
    }

    /// The ids of a menu's items, as the source's tests read them.
    fn ids(menu: Option<Vec<Vec<DefaultItem>>>) -> Option<Vec<Vec<&'static str>>> {
        menu.map(|groups| {
            groups
                .iter()
                .map(|g| {
                    g.iter()
                        .map(|i| match i {
                            DefaultItem::Lead(Lead::View { .. }) => "view",
                            DefaultItem::Lead(Lead::Send(_)) => "send",
                            DefaultItem::CopyName(_) => "copy-name",
                            DefaultItem::OpenSpace(_) => "open-space",
                            DefaultItem::OpenLink(_) => "open-link",
                            DefaultItem::CopyLink(_) => "copy-link",
                            DefaultItem::OpenMedia(..) => "open-media",
                            DefaultItem::CopyImage(_) => "copy-image",
                            DefaultItem::CopyMediaLink(..) => "copy-media-link",
                        })
                        .collect()
                })
                .collect()
        })
    }

    fn image() -> MenuTarget {
        MenuTarget { media: Some(Media { video: false, src: "https://api.example/a.png".into(), decrypted: false }), ..Default::default() }
    }

    fn view() -> Lead {
        Lead::View { src: "https://api.example/a.png".into(), alt: String::new(), size: None }
    }

    #[test]
    fn view_or_send_comes_first_then_what_the_picture_has() {
        assert_eq!(ids(default_menu_of(&MenuTarget { lead: Some(view()), ..image() })), Some(vec![vec!["view"], vec!["open-media", "copy-image", "copy-media-link"]]));
        assert_eq!(ids(default_menu_of(&MenuTarget { lead: Some(Lead::Send("https://g.example/a.gif".into())), ..image() })), Some(vec![vec!["send"], vec!["open-media", "copy-image", "copy-media-link"]]));
        // A decrypted picture's View, then its bytes.
        let decrypted = MenuTarget { media: Some(Media { video: false, src: "sealed:f".into(), decrypted: true }), lead: Some(view()), ..Default::default() };
        assert_eq!(ids(default_menu_of(&decrypted)), Some(vec![vec!["view"], vec!["copy-image"]]));
    }

    #[test]
    fn no_view_or_send_without_the_picture() {
        assert_eq!(default_menu_of(&MenuTarget { lead: Some(view()), ..Default::default() }), None);
    }

    #[test]
    fn a_stickers_name_to_copy_and_its_space_while_the_user_is_in_it() {
        let sticker = MenuTarget { lead: Some(view()), sticker: Some(("party".into(), Some("s1".into()))), ..image() };
        let menu = default_menu_of(&sticker);
        assert_eq!(ids(menu.clone()), Some(vec![vec!["view"], vec!["copy-name", "open-space"], vec!["open-media", "copy-image", "copy-media-link"]]));
        assert_eq!(menu.unwrap()[1], vec![DefaultItem::CopyName("party".into()), DefaultItem::OpenSpace("s1".into())]);
        // A default sticker (no Space), drawn from the app's own bytes: its name alone.
        assert_eq!(ids(default_menu_of(&MenuTarget { sticker: Some(("ghost".into(), None)), ..Default::default() })), Some(vec![vec!["copy-name"]]));
    }

    #[test]
    fn shift_f10_and_the_context_menu_key_open_it_and_no_other_key() {
        let key = |k: &str, f: fn(&mut gpui::Modifiers)| {
            let mut modifiers = gpui::Modifiers::default();
            f(&mut modifiers);
            is_menu_key(&gpui::Keystroke { modifiers, key: k.into(), key_char: None })
        };
        assert!(key("menu", |_| {}));
        assert!(key("f10", |m| m.shift = true));
        assert!(!key("f10", |_| {}));
        assert!(!key("f10", |m| {
            m.shift = true;
            m.control = true;
        }));
        assert!(!key("menu", |m| m.alt = true));
        assert!(!key("enter", |_| {}));
    }

    #[test]
    fn a_menu_the_keyboard_opens_goes_to_its_elements_bottom_left_inside_the_window() {
        use gpui::{bounds, point, px, size};
        let view = size(px(800.), px(600.));
        assert_eq!(key_menu_point(bounds(point(px(100.), px(100.)), size(px(50.), px(40.))), view), point(px(100.), px(140.)));
        assert_eq!(key_menu_point(bounds(point(px(-20.), px(880.)), size(px(50.), px(20.))), view), point(px(0.), px(599.)));
    }

    #[test]
    fn a_picture_is_copied_as_a_png() {
        let mut gif = Vec::new();
        image::codecs::gif::GifEncoder::new(&mut gif).encode(&[255, 0, 0, 255], 1, 1, image::ExtendedColorType::Rgba8).unwrap();
        let png = png_of(&gif).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        assert!(png_of(b"not a picture").is_none());
    }
}
