//! DefaultContextMenu and lib/default-menu.ts: Duvet's own right-click menu where nothing of the app draws one (#423).
//! A menu of the app's own (a message's, a member's) takes the right-click first; this one gets what they leave, as
//! MessageList's pickMenu leaves links, pictures and videos to it: a link's Open link and Copy link, a picture's Open
//! image, Copy image and Copy image link, a video's Open video and Copy video link.
//!
//! The selected text's group (Copy, Quote in reply, Search Duvet) waits for text selection in messages, which the port
//! doesn't have yet.
use std::io::Read as _;

use gpui::{AnyElement, App, AppContext as _, ClipboardItem, Context, Pixels, Point, SharedString, Window};

use crate::i18n::t;
use crate::shell::AppView;
use crate::ui;

/// One of the menu's items, and what it acts on.
#[derive(Clone, Debug, PartialEq)]
pub enum DefaultItem {
    OpenLink(String),
    CopyLink(String),
    /// A picture's (false) or a video's (true) address.
    OpenMedia(bool, String),
    CopyImage(String),
    CopyMediaLink(bool, String),
}

/// defaultMenuOf: the link's group, then the picture's or the video's; None where there's nothing to act on.
pub fn default_menu_of(link: Option<&str>, media: Option<(bool, &str)>) -> Option<Vec<Vec<DefaultItem>>> {
    let mut groups = vec![];
    if let Some(href) = link.filter(|h| is_web(h) || h.starts_with("mailto:")) {
        groups.push(vec![DefaultItem::OpenLink(href.to_string()), DefaultItem::CopyLink(href.to_string())]);
    }
    if let Some((video, src)) = media.filter(|(_, s)| is_web(s)) {
        let mut group = vec![DefaultItem::OpenMedia(video, src.to_string())];
        if !video {
            group.push(DefaultItem::CopyImage(src.to_string()));
        }
        group.push(DefaultItem::CopyMediaLink(video, src.to_string()));
        groups.push(group);
    }
    (!groups.is_empty()).then_some(groups)
}

fn is_web(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

fn label_of(item: &DefaultItem) -> String {
    t(match item {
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

/// A right-click handler that opens the menu of a picture (false) or a video (true) at the pointer, before the
/// message's own menu (which it stops).
pub fn media_menu(entity: gpui::WeakEntity<AppView>, video: bool, src: String) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    move |ev, _, cx| {
        let Some(groups) = default_menu_of(None, Some((video, &src))) else { return };
        cx.stop_propagation();
        let at = ev.position;
        let _ = entity.update(cx, |this, cx| this.open_default_menu(at, groups, cx));
    }
}

/// The menu of a link in a message's text, at the pointer (the text's own right-click, Names::on_menu).
pub fn link_menu(entity: gpui::WeakEntity<AppView>) -> crate::chat::markdown::OnClick {
    std::rc::Rc::new(move |target, at, _, cx| {
        let crate::chat::markdown::Target::Link(href) = target else { return };
        let Some(groups) = default_menu_of(Some(href), None) else { return };
        let _ = entity.update(cx, |this, cx| this.open_default_menu(at, groups, cx));
    })
}

impl AppView {
    pub(crate) fn open_default_menu(&mut self, at: Point<Pixels>, groups: Vec<Vec<DefaultItem>>, cx: &mut Context<Self>) {
        self.default_menu = Some(DefaultMenu { at, groups });
        cx.notify();
    }

    fn act_default(&mut self, item: DefaultItem, cx: &mut Context<Self>) {
        self.default_menu = None;
        match item {
            DefaultItem::OpenLink(href) | DefaultItem::OpenMedia(_, href) => cx.open_url(&href),
            DefaultItem::CopyLink(href) | DefaultItem::CopyMediaLink(_, href) => cx.write_to_clipboard(ClipboardItem::new_string(href)),
            DefaultItem::CopyImage(src) => self.copy_image(src, cx),
        }
        cx.notify();
    }

    /// copyImage: the picture's bytes, made a PNG, on the clipboard; a failure says so.
    fn copy_image(&mut self, src: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let png = cx
                .background_spawn(async move {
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
        let mut items = vec![];
        for (i, group) in menu.groups.iter().enumerate() {
            if i > 0 {
                items.push(ui::menu::menu_separator(cx));
            }
            for (j, item) in group.iter().enumerate() {
                let it = item.clone();
                items.push(ui::menu::menu_item(SharedString::from(format!("default-{i}-{j}")), Some(icon_of(item)), label_of(item), None, false, false, cx.listener(move |this, _, _, cx| this.act_default(it.clone(), cx)), cx));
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

    #[test]
    fn a_link_and_a_picture_get_their_groups() {
        let link = "https://duvet.chat/docs";
        assert_eq!(default_menu_of(Some(link), None), Some(vec![vec![DefaultItem::OpenLink(link.into()), DefaultItem::CopyLink(link.into())]]));
        let pic = "https://cdn.example/a.png";
        assert_eq!(default_menu_of(None, Some((false, pic))), Some(vec![vec![DefaultItem::OpenMedia(false, pic.into()), DefaultItem::CopyImage(pic.into()), DefaultItem::CopyMediaLink(false, pic.into())]]));
        // A video has no Copy video.
        assert_eq!(default_menu_of(None, Some((true, pic))).unwrap()[0].len(), 2);
        // A picture in a link: both groups.
        assert_eq!(default_menu_of(Some(link), Some((false, pic))).unwrap().len(), 2);
    }

    #[test]
    fn nothing_to_act_on_opens_nothing() {
        assert_eq!(default_menu_of(None, None), None);
        assert_eq!(default_menu_of(Some("duvet://x"), Some((false, "data:image/png;base64,AA"))), None);
        assert!(default_menu_of(Some("mailto:a@b.example"), None).is_some());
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
