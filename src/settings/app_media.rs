//! Settings → Appearance, Language and Activity privacy (SettingsScreen.svelte): the theme and the messages' look as
//! ChoiceCards, the shell's layout as Segmented rows, the code blocks' theme, faces in voice; the app's language; and
//! what the desktop app shares as the user's activity. Each is saved on this device.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};

use super::recipes;
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::storage::Storage;
use crate::theme::{radius, theme};
use crate::ui::{self, LitHover, Size, Variant, focus::FocusStop, text_input::{InputEvent, TextInput}, toast::Kind};

/// lib/message-layout.ts's key, and the platform's default: flat rows on Windows, Linux and the web.
pub const MESSAGE_LAYOUT_KEY: &str = "duvet.messages.layout.v1";
pub const DEFAULT_MESSAGE_LAYOUT: &str = "flat";
const VOICE_FACES_KEY: &str = "duvet_voice_faces";
const SHARE_SPOTIFY_KEY: &str = "duvet_share_spotify";
const SHARE_GAMES_KEY: &str = "duvet_share_game_activity";
pub const CODE_THEME_KEY: &str = "duvet.code_theme_url";

/// parseMessageLayout: "bubbles" or "flat", else the platform's default.
pub fn parse_message_layout(raw: Option<&str>) -> &'static str {
    match raw {
        Some("bubbles") => "bubbles",
        Some("flat") => "flat",
        _ => DEFAULT_MESSAGE_LAYOUT,
    }
}

pub fn message_layout() -> &'static str {
    parse_message_layout(Storage::shared().get(MESSAGE_LAYOUT_KEY).as_deref())
}

/// A flag saved as "true" or "false", with its default for none.
fn flag(key: &str, default: bool) -> bool {
    match Storage::shared().get(key).as_deref() {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

pub fn voice_faces() -> bool {
    flag(VOICE_FACES_KEY, false)
}

pub fn share_spotify() -> bool {
    flag(SHARE_SPOTIFY_KEY, true)
}

pub fn share_games() -> bool {
    flag(SHARE_GAMES_KEY, true)
}

/// The language picker's state, and the code theme's field.
pub struct AppMediaForm {
    pub language: Rc<Cell<Bounds<Pixels>>>,
    pub language_open: bool,
    pub code_theme: gpui::Entity<TextInput>,
    pub saving_theme: bool,
}

impl AppMediaForm {
    pub fn new(cx: &mut Context<AppView>) -> Self {
        let code_theme = cx.new(|cx| {
            let mut i = TextInput::new(cx, "https://raw.githubusercontent.com/.../theme.json");
            i.set_text(Storage::shared().get(CODE_THEME_KEY).unwrap_or_default(), cx);
            i
        });
        cx.subscribe(&code_theme, |this, _, ev: &InputEvent, cx| match ev {
            InputEvent::Submitted => this.save_code_theme(cx),
            _ => cx.notify(),
        })
        .detach();
        AppMediaForm { language: Default::default(), language_open: false, code_theme, saving_theme: false }
    }
}

/// Segmented: a track of equal options, the chosen one on the raised thumb, `width` wide: its labels' room in a
/// settings row, a share of a sheet's body.
pub fn segmented(id: &str, options: &[(String, bool)], width: impl Into<gpui::Length>, on_pick: impl Fn(usize, &mut Window, &mut gpui::App) + 'static, cx: &gpui::App) -> AnyElement {
    let th = theme(cx);
    let on_pick = Rc::new(on_pick);
    let width: gpui::Length = width.into();
    // A radio group (RadioGroup): its chosen option is its one stop, else its first; the others take the focus on a press,
    // and its arrows, Home and End move the focus and the check among them.
    let (stops, keys) = (ui::focus::Stops::default(), on_pick.clone());
    let mut track = div()
        .flex_none()
        .w(width)
        .flex()
        .p(px(3.))
        .rounded(radius::CONTROL)
        .bg(th.c.seg_track)
        .on_key_down(ui::focus::radio_keys(&stops, false, move |i, w, cx| keys(i, w, cx)));
    let any = options.iter().any(|(_, chosen)| *chosen);
    for (i, (label, chosen)) in options.iter().enumerate() {
        let pick = on_pick.clone();
        let ink = th.c.ink;
        track = track.child(
            div()
                .id(SharedString::from(format!("{id}-{i}")))
                .min_w_0()
                .flex_1()
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .px(px(10.))
                .rounded(px(8.))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .when(*chosen, |d| d.bg(th.c.seg_thumb).text_color(th.c.ink).shadow(th.shadow.control.clone()))
                .when(!*chosen, |d| d.text_color(th.c.ink2))
                .lit_hover(move |s| if *chosen { s } else { s.text_color(ink) })
                .on_click(move |_, w, cx| pick(i, w, cx))
                .child(div().truncate().child(label.clone()))
                .focus_stop(px(0.), None)
                .tab_stop(*chosen || (!any && i == 0))
                .listed(&stops, i),
        );
    }
    track.into_any_element()
}

/// The width a Segmented takes for its labels: each option as wide as the widest, as its grid of equal columns.
fn segmented_width(labels: &[String]) -> Pixels {
    let widest = labels.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
    px(labels.len() as f32 * (widest * 7.2 + 20.) + 6.)
}

/// miniWindow: a window in miniature, its column and three messages, light or dark.
fn mini_window(dark: bool) -> gpui::Div {
    let c = |dark_hex: u32, light_hex: u32| -> Hsla { gpui::rgb(if dark { dark_hex } else { light_hex }).into() };
    let pill = |w: f32, fill: Hsla| div().h(px(7.)).w(relative(w)).rounded_full().bg(fill);
    div()
        .h_full()
        .min_w_0()
        .flex_1()
        .flex()
        .bg(c(0x07070a, 0xf5f7ff))
        .child(div().h_full().w(relative(0.3)).flex_none().bg(c(0x0d0d12, 0xedf1ff)))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .justify_end()
                .gap(px(5.))
                .p(px(8.))
                .child(pill(0.58, c(0x1a1a22, 0xffffff)))
                .child(div().flex().justify_end().child(pill(0.42, gpui::rgb(0x0b6fe8).into())))
                .child(pill(0.5, c(0x1a1a22, 0xffffff))),
        )
}

/// layoutPreview: bubbles, or flat rows with their avatars.
fn layout_preview(bubbles: bool, cx: &gpui::App) -> gpui::Div {
    let th = theme(cx);
    let mut d = div().size_full().flex().flex_col().justify_center().gap(px(7.)).p(px(12.)).bg(th.c.bg);
    if bubbles {
        d = d
            .child(div().h(px(14.)).w(relative(0.58)).rounded_full().bg(th.c.card).shadow(th.shadow.raised.clone()))
            .child(div().flex().justify_end().child(div().h(px(14.)).w(relative(0.44)).rounded_full().bg(th.c.azure)))
            .child(div().h(px(14.)).w(relative(0.5)).rounded_full().bg(th.c.card).shadow(th.shadow.raised.clone()));
    } else {
        for w in [0.62, 0.78, 0.54] {
            d = d.child(div().flex().items_center().gap(px(6.)).child(div().size(px(14.)).flex_none().rounded_full().bg(th.c.secondary_fill)).child(div().h(px(5.)).w(relative(w)).rounded_full().bg(crate::theme::mix_alpha(th.c.ink2, 0.35))));
        }
    }
    d
}

/// ChoiceCards: a few looks side by side, each a picture with its name (and a tag), the chosen one ringed in the accent.
/// A picture's hairline is a border outside its 16:10 (box-content), pulled back by as much (-m-px), its corners 1 px
/// rounder; picked, the border turns to the accent, with 2.5 px more of it around (#800).
fn choice_cards(id: &str, cards: Vec<(String, Option<String>, bool, AnyElement)>, on_pick: impl Fn(usize, &mut Window, &mut gpui::App) + 'static, cx: &gpui::App) -> AnyElement {
    let th = theme(cx);
    let on_pick = Rc::new(on_pick);
    // A radio group (RadioGroup): its chosen card is its one stop, else its first; the others take the focus on a press,
    // and its arrows, Home and End move the focus and the check among them.
    let (stops, keys) = (ui::focus::Stops::default(), on_pick.clone());
    let mut row = div().flex().gap(px(14.)).p(px(16.)).on_key_down(ui::focus::radio_keys(&stops, false, move |i, w, cx| keys(i, w, cx)));
    let any = cards.iter().any(|(_, _, chosen, _)| *chosen);
    for (i, (label, tag, chosen, preview)) in cards.into_iter().enumerate() {
        let pick = on_pick.clone();
        // The 16:10 is the border's inside: GPUI's aspect ratio sizes a box with its border, so it's its child's.
        let mut frame = div().w_full().child(preview);
        frame.style().aspect_ratio = Some(1.6);
        let picture = div().relative().m(px(-1.)).overflow_hidden().rounded(px(13.)).border_1().border_color(if chosen { th.c.accent } else { th.c.line }).child(frame);
        // The ring round the border, beside the picture, which clips what's in it: 2.5 px out of the border's 1.
        let ring = chosen.then(|| ui::ring(2.5, th.c.accent, px(13.)).inset(px(-3.5)));
        row = row.child(
            div()
                .id(SharedString::from(format!("{id}-{i}")))
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(move |_, w, cx| pick(i, w, cx))
                .child(div().relative().child(picture).children(ring))
                .child(
                    div()
                        .px(px(2.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.c.ink)
                        .child(label)
                        .children(tag.map(|tg| recipes::tag(tg, th.c.secondary_fill, th.c.ink2))),
                )
                .focus_stop(px(0.), None)
                .tab_stop(chosen || (!any && i == 0))
                .listed(&stops, i),
        );
    }
    row.into_any_element()
}

impl AppView {
    fn media_form(&mut self) -> Option<&mut AppMediaForm> {
        self.settings.as_mut().map(|s| &mut s.app_media)
    }

    pub(crate) fn appearance_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let view = cx.entity().downgrade();
        let mut out = vec![];

        // Theme.
        let pref = crate::theme::stored_pref();
        use crate::theme::Pref;
        let themes = [(Pref::System, "settings_theme_system"), (Pref::Light, "settings_theme_light"), (Pref::Dark, "settings_theme_dark")];
        let cards = themes
            .iter()
            .map(|(p, key)| {
                let preview = match p {
                    Pref::System => div().size_full().flex().child(mini_window(false)).child(mini_window(true)),
                    other => div().size_full().flex().child(mini_window(*other == Pref::Dark)),
                };
                (t(key), None, *p == pref, preview.into_any_element())
            })
            .collect();
        let v = view.clone();
        let theme_cards = choice_cards("theme-card", cards, move |i, window, cx| {
            crate::theme::set_pref(themes[i].0, window, cx);
            let _ = v.update(cx, |_, cx| cx.notify());
        }, cx);
        out.push(group_flush(t("settings_theme_title"), t("settings_theme_note"), theme_cards, cx));

        // Messages: bubbles or flat rows.
        let layout = message_layout();
        let layouts = [("bubbles", "settings_messages_bubbles"), ("flat", "settings_messages_flat")];
        let cards = layouts
            .iter()
            .map(|(value, key)| (t(key), (*value == DEFAULT_MESSAGE_LAYOUT).then(|| t("settings_messages_default")), *value == layout, layout_preview(*value == "bubbles", cx).into_any_element()))
            .collect();
        let v = view.clone();
        let layout_cards = choice_cards("layout-card", cards, move |i, _, cx| {
            Storage::shared().set(MESSAGE_LAYOUT_KEY, layouts[i].0);
            let _ = v.update(cx, |_, cx| cx.notify());
        }, cx);
        out.push(group_flush(t("settings_messages_title"), t("settings_messages_note"), layout_cards, cx));

        // Layout: the spaces column, the open chats, keyboard navigation.
        let lp = self.layout.clone();
        let seg = |id: &str, keys: [&str; 2], first: bool, set: fn(&mut crate::shell::edge::LayoutPrefs, bool), cx: &mut Context<Self>| -> AnyElement {
            let labels = vec![t(keys[0]), t(keys[1])];
            let width = segmented_width(&labels);
            let opts = vec![(labels[0].clone(), first), (labels[1].clone(), !first)];
            let v = cx.entity().downgrade();
            segmented(id, &opts, width, move |i, _, cx| {
                let _ = v.update(cx, |this, cx| {
                    set(&mut this.layout, i == 0);
                    crate::shell::edge::save_layout_prefs(&this.layout);
                    cx.notify();
                });
            }, cx)
        };
        // The open chats: tabs on top, a vertical list, or hidden (#777), which the tabs' toggle shows again where they
        // were hidden from.
        let chats = {
            const MODES: [&str; 3] = ["tabs", "vertical", "hidden"];
            let labels: Vec<String> = ["settings_open_chats_tabs", "settings_open_chats_vertical", "settings_open_chats_hidden"].iter().map(|k| t(k)).collect();
            let width = segmented_width(&labels);
            let opts: Vec<(String, bool)> = labels.into_iter().zip(MODES).map(|(label, mode)| (label, lp.open_chats == mode)).collect();
            let v = cx.entity().downgrade();
            segmented("seg-chats", &opts, width, move |i, _, cx| {
                let _ = v.update(cx, |this, cx| this.set_open_chats(MODES[i], cx));
            }, cx)
        };
        let rows = vec![
            recipes::row(None, t("settings_open_chats_label"), Some(t("settings_open_chats_line")), false, vec![chats], cx),
            recipes::row(None, t("settings_keyboard_label"), Some(t("settings_keyboard_line")), false, vec![seg("seg-keys", ["settings_keyboard_off", "settings_keyboard_on"], !lp.keyboard_navigation, |l, first| l.keyboard_navigation = !first, cx)], cx),
        ];
        out.push(recipes::group(Some(t("settings_layout_title")), None, false, rows, cx));

        // Accessibility: reduced motion, saved on this device (#399): as the system asks, or on or off whatever it asks.
        let motion = {
            use crate::motion::Pref;
            const PREFS: [Pref; 3] = [Pref::System, Pref::Reduce, Pref::Full];
            let picked = crate::motion::pref();
            let labels: Vec<String> = ["settings_motion_system", "settings_motion_on", "settings_motion_off"].iter().map(|k| t(k)).collect();
            let width = segmented_width(&labels);
            let opts: Vec<(String, bool)> = labels.into_iter().zip(PREFS).map(|(label, pref)| (label, pref == picked)).collect();
            let v = cx.entity().downgrade();
            segmented("seg-motion", &opts, width, move |i, _, cx| {
                crate::motion::set_pref(PREFS[i], cx);
                let _ = v.update(cx, |_, cx| cx.notify());
            }, cx)
        };
        let rows = vec![recipes::row(None, t("settings_motion_label"), Some(t("settings_motion_line")), false, vec![motion], cx)];
        out.push(recipes::group(Some(t("settings_accessibility_title")), None, false, rows, cx));

        // Code blocks: a VS Code theme's URL, and a preview.
        if let Some(f) = self.settings.as_ref().map(|s| &s.app_media) {
            let typed = !f.code_theme.read(cx).text().is_empty();
            let saving = f.saving_theme;
            let mut apply = ui::button("code-apply", if saving { t("settings_loading") } else { t("settings_code_theme_apply") }, Variant::Primary, Size::Md, saving, cx).h(px(44.));
            if !saving {
                apply = apply.on_click(cx.listener(|this, _, _, cx| this.save_code_theme(cx)));
            }
            let field = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().min_w_0().flex_1().child(ui::field(&f.code_theme, true, false, None, window, cx)))
                .child(apply)
                .when(typed, |d| {
                    d.child(ui::button("code-reset", t("settings_code_theme_reset_button"), Variant::Quiet, Size::Md, false, cx).h(px(44.)).on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.media_form() {
                            let input = f.code_theme.clone();
                            input.update(cx, |i, cx| i.set_text("", cx));
                        }
                        this.save_code_theme(cx);
                    })))
                });
            let sample = "```go\npackage main\n\nimport \"fmt\"\n\nfunc main() {\n\tnames := []string{\"Alice\", \"Bob\"}\n\tfor _, name := range names {\n\t\tfmt.Printf(\"Hello, %s!\\n\", name)\n\t}\n}\n```";
            let preview = crate::chat::markdown::render_at(sample, &Default::default(), 14.5, th.c.ink, crate::chat::markdown::Tone::Bare, &th);
            let inside = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(div().child(recipes::label(t("settings_code_theme_label"), cx)).child(field))
                .child(div().child(recipes::label(t("settings_code_preview"), cx)).child(div().font_family(crate::theme::faces::CONTENT).child(preview)));
            out.push(recipes::group(Some(t("settings_code_title")), Some(t("settings_code_note")), true, vec![inside.into_any_element()], cx));
        }

        // Voice: faces in place of avatars.
        let faces = voice_faces();
        let toggle = ui::toggle("voice-faces", faces, false, cx).on_click(cx.listener(move |_, _, _, cx| {
            Storage::shared().set(VOICE_FACES_KEY, if faces { "false" } else { "true" });
            cx.notify();
        }));
        out.push(recipes::group(Some(t("settings_voice_title")), None, false, vec![recipes::row(None, t("settings_voice_faces"), Some(t("settings_voice_faces_line")), false, vec![toggle.into_any_element()], cx)], cx));
        out
    }

    /// handleSaveTheme: a URL is fetched and kept when it reads as a VS Code theme; none goes back to the default.
    fn save_code_theme(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.media_form() else { return };
        if f.saving_theme {
            return;
        }
        let url = f.code_theme.read(cx).text().trim().to_string();
        f.saving_theme = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let fetched = url.clone();
            let res = cx
                .background_spawn(async move {
                    if fetched.is_empty() {
                        Storage::shared().remove(CODE_THEME_KEY);
                        crate::chat::highlight::set_custom_theme(None);
                        return Ok(false);
                    }
                    let text = ureq::get(&fetched).timeout(std::time::Duration::from_secs(20)).call()?.into_string()?;
                    let json: serde_json::Value = serde_json::from_str(&crate::chat::highlight::strip_jsonc(&text))?;
                    if !(json.get("tokenColors").is_some() || json.get("colors").is_some()) {
                        anyhow::bail!(t("settings_code_theme_failed"));
                    }
                    crate::chat::highlight::set_custom_theme(Some(&json));
                    Storage::shared().set(CODE_THEME_KEY, &fetched);
                    Ok::<bool, anyhow::Error>(true)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(true) => this.toast(t("settings_code_theme_applied"), Kind::Success, cx),
                    Ok(false) => this.toast(t("settings_code_theme_reset"), Kind::Success, cx),
                    Err(_) => this.toast(t("settings_code_theme_failed"), Kind::Error, cx),
                }
                if let Some(f) = this.media_form() {
                    f.saving_theme = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn language_section(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let Some(f) = self.settings.as_ref().map(|s| &s.app_media) else { return vec![] };
        let pref = crate::i18n::locale_pref();
        let system_label = tv("settings_language_system", &[("language", crate::i18n::locale_name(&crate::i18n::system_locale()).into())]);
        let mark = |code: Option<&str>| -> AnyElement {
            match code {
                None => ui::lucide("monitor", 16., th.c.ink2).into_any_element(),
                Some(c) => div().w(px(18.)).flex().justify_center().child(crate::ui::twemoji::emoji_element(&crate::i18n::locale_flag(c), 16.)).into_any_element(),
            }
        };
        let chosen_label = match pref.as_deref() {
            Some(c) => crate::i18n::locale_name(c).to_string(),
            None => system_label.clone(),
        };
        let bounds = f.language.clone();
        let field = ui::select::select_field("app-language", "", bounds, true, cx.listener(|this, _, _, cx| {
            if let Some(f) = this.media_form() {
                f.language_open = !f.language_open;
            }
            cx.notify();
        }), cx)
        .w(px(224.))
        .pl(px(10.))
        .child(div().absolute().left(px(10.)).top_0().bottom_0().flex().items_center().gap(px(8.)).pr(px(32.)).child(mark(pref.as_deref())).child(div().min_w_0().truncate().child(chosen_label.clone())))
        .tooltip(ui::tooltip::tip(chosen_label, None));
        let row = recipes::row(None, t("settings_language_label"), Some(t("settings_language_note")), false, vec![field.into_any_element()], cx);
        vec![recipes::group(None, None, false, vec![row], cx)]
    }

    /// The language picker's list, over the sheet: Match system, then each language with its flag.
    pub(crate) fn language_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.settings.as_ref().map(|s| &s.app_media).filter(|f| f.language_open)?;
        let th = theme(cx).clone();
        let pref = crate::i18n::locale_pref();
        let system_label = tv("settings_language_system", &[("language", crate::i18n::locale_name(&crate::i18n::system_locale()).into())]);
        let mut options: Vec<AnyElement> = vec![];
        let entries: Vec<(Option<&'static str>, String)> = std::iter::once((None, system_label)).chain(crate::i18n::SHIPPED.iter().map(|c| (Some(*c), crate::i18n::locale_name(c).to_string()))).collect();
        for (code, label) in entries {
            let picked = pref.as_deref() == code;
            let mark: AnyElement = match code {
                None => ui::lucide("monitor", 16., th.c.ink2).into_any_element(),
                Some(c) => crate::ui::twemoji::emoji_element(&crate::i18n::locale_flag(c), 16.),
            };
            let tint = th.c.accent_tint;
            let row = div()
                .id(SharedString::from(format!("lang-{}", code.unwrap_or("system"))))
                .min_h(px(32.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .py(px(6.))
                .pl(px(8.))
                .pr(px(10.))
                .rounded(radius::TILE)
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.c.ink)
                .cursor_pointer()
                .child(div().w(px(18.)).flex_none().flex().justify_center().child(mark))
                .child(div().min_w_0().flex_1().truncate().child(label.clone()))
                .when(picked, |d| d.child(ui::lucide("check", 15., th.c.accent_text)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    crate::i18n::set_locale_pref(code);
                    if let Some(f) = this.media_form() {
                        f.language_open = false;
                    }
                    window.refresh();
                    cx.notify();
                }));
            // Select.Item: the list opens on the chosen one, and typeahead reads its name.
            options.push(ui::menu::entry(row, label, tint).chosen(picked).into_any_element());
        }
        let view = cx.entity().downgrade();
        // The list scrolls past 20rem, as the source's Select.Content, to the option the keys move to (scrollIntoView),
        // its scroll kept while it's open.
        let scroll = window.use_keyed_state("lang-list-scroll", cx, |_, _| gpui::ScrollHandle::new()).read(cx).clone();
        let options = vec![div().id("lang-list").max_h(px(320.)).overflow_y_scroll().track_scroll(&scroll).flex().flex_col().children(options).into_any_element()];
        Some(ui::select::select_menu(f.language.get(), options, Some(crate::motion::Surface::Float), Some(scroll), move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(f) = this.media_form() {
                    f.language_open = false;
                }
                cx.notify();
            });
        }, cx))
    }

    pub(crate) fn activity_section(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let toggle_row = |id: &'static str, key: &'static str, on: bool, label: &str, line: &str, cx: &mut Context<Self>| {
            let toggle = ui::toggle(id, on, false, cx).on_click(cx.listener(move |_, _, _, cx| {
                Storage::shared().set(key, if on { "false" } else { "true" });
                cx.notify();
            }));
            recipes::row(None, t(label), Some(t(line)), false, vec![toggle.into_any_element()], cx)
        };
        let rows = vec![
            toggle_row("share-spotify", SHARE_SPOTIFY_KEY, share_spotify(), "settings_activity_spotify", "settings_activity_spotify_line", cx),
            toggle_row("share-games", SHARE_GAMES_KEY, share_games(), "settings_activity_games", "settings_activity_games_line", cx),
        ];
        vec![recipes::group(None, None, false, rows, cx)]
    }
}

/// A group whose card holds the caller's own inside with no padding of the card's (ChoiceCards pads itself).
fn group_flush(title: String, note: String, inside: AnyElement, cx: &gpui::App) -> AnyElement {
    gpui::div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(div().min_h(px(24.)).flex().items_center().child(recipes::group_title(title, cx)))
        .child(recipes::card(cx).child(inside))
        .child(recipes::note(note, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_layout_is_bubbles_or_flat_else_the_platforms() {
        assert_eq!(parse_message_layout(Some("bubbles")), "bubbles");
        assert_eq!(parse_message_layout(Some("flat")), "flat");
        assert_eq!(parse_message_layout(Some("cards")), "flat");
        assert_eq!(parse_message_layout(None), "flat");
    }
}
