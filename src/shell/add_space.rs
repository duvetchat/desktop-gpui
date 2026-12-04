//! AddSpaceModal.svelte and JoinInviteModal.svelte: Add a Space, from Create's Space row, the Spaces heading's «+» and
//! the sidebar's Join or create (while the user is in no Space). Each time it opens, it opens on Create, empty. Its
//! Create half makes a Space from its name (required, 64 characters at most) and a description (optional, 256), then
//! closes, and the Space comes with the gateway's SPACE_CREATE; a refusal says why under the fields. Its Join half
//! takes an invite's code or link and, on Preview, closes and opens Join a Space on that code: the invite's Space (its
//! initial, name, description and members) while it loads and once it has, then Accept invite, which joins it and
//! closes. Neither leaves a press on the scrim or Esc without closing it, nor takes the caret into a field as it opens:
//! the sheet has the focus, as the source's close button has it, and gives it back where it was as it closes.
use std::sync::LazyLock;

use gpui::{
    AnyElement, AppContext, Context, Entity, FocusHandle, FontWeight, HighlightStyle, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled, StyledText, Window, div, prelude::FluentBuilder, px, relative,
};
use regex::Regex;
use serde::Deserialize;

use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::theme::{faces, mix_alpha, theme};
use crate::ui::{self, Size, Variant, text_input::{InputEvent, TextInput}};

/// The sheet's width (`max-w-[440px]`), and Join a Space's (`max-w-[420px]`).
const ADD_SPACE_WIDTH: f32 = 440.;
const JOIN_WIDTH: f32 = 420.;

/// extractCode: an invite's code in what was typed or pasted, trimmed: a link's `code=` (`invite?code=abc123`),
/// decoded; else an `/invite/abc123` path's code, as it is; else an `#invite:abc123` fragment's, decoded; else the text
/// itself. None where the code holds an escape that doesn't decode, on which the source's decodeURIComponent throws and
/// its Preview does nothing.
pub fn extract_code(input: &str) -> Option<String> {
    static QUERY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[?&]code=([^&#\s]+)").unwrap());
    static PATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/invite/([^/?#\s]+)").unwrap());
    static FRAGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"#invite:(\S+)").unwrap());
    let value = input.trim();
    if let Some(c) = QUERY.captures(value) {
        return crate::ui::clipboard_image::percent_decode(&c[1]);
    }
    if let Some(c) = PATH.captures(value) {
        return Some(c[1].to_string());
    }
    if let Some(c) = FRAGMENT.captures(value) {
        return crate::ui::clipboard_image::percent_decode(&c[1]);
    }
    Some(value.to_string())
}

/// codeSegment (lib/api/invites.ts): an invite's code as one segment of its path, as encodeURIComponent writes it. One
/// that can't be one ("", or "." and "..", which a URL resolves as folders) is no invite at all, and reads as the API's
/// answer to a code it doesn't know (error_invite_gone).
pub fn code_segment(code: &str) -> Option<String> {
    let segment = crate::shell::invite::urlencoding(code);
    (!matches!(segment.as_str(), "" | "." | "..")).then_some(segment)
}

/// createSpace's body: the name trimmed, and the description trimmed when there's one. None without a name.
pub fn new_space(name: &str, description: &str) -> Option<serde_json::Value> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let mut body = serde_json::json!({ "name": name });
    if !description.trim().is_empty() {
        body["description"] = description.trim().into();
    }
    Some(body)
}

/// InviteInfo: what Join a Space shows of the invite's Space.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct InviteInfo {
    pub space_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub member_count: i64,
}

pub struct AddSpace {
    /// The Join half is shown (modalTab), else the Create half.
    pub join: bool,
    pub name: Entity<TextInput>,
    pub description: Entity<TextInput>,
    pub code: Entity<TextInput>,
    pub creating: bool,
    /// createError.
    pub error: Option<String>,
    pub focus: FocusHandle,
    /// What had the focus as it opened, which has it back as it closes.
    pub back: Option<FocusHandle>,
}

pub struct JoinInvite {
    pub code: String,
    pub invite: Option<InviteInfo>,
    pub loading: bool,
    pub joining: bool,
    pub load_error: Option<String>,
    pub join_error: Option<String>,
    pub focus: FocusHandle,
    pub back: Option<FocusHandle>,
}

impl AppView {
    /// Opens Add a Space on Create, empty.
    pub(crate) fn open_add_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut field = |placeholder: &str, max: Option<usize>| {
            let input = cx.new(|cx| {
                let mut i = TextInput::new(cx, t(placeholder));
                if let Some(max) = max {
                    i.set_max_len(max);
                }
                i
            });
            // The buttons follow what's typed.
            cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify()).detach();
            input
        };
        let (name, description, code) = (field("people_add_space_name_placeholder", Some(64)), field("people_add_space_description_placeholder", Some(256)), field("people_add_space_code_placeholder", None));
        let focus = cx.focus_handle();
        self.focus_soon = Some(focus.clone());
        self.add_space = Some(AddSpace { join: false, name, description, code, creating: false, error: None, focus, back: window.focused(cx) });
        cx.notify();
    }

    /// Closes it, the focus going back where it was as it opened.
    fn close_add_space(&mut self, cx: &mut Context<Self>) {
        if let Some(back) = self.add_space.take().and_then(|a| a.back) {
            self.focus_soon = Some(back);
        }
        cx.notify();
    }

    /// The Create or Join half picked: the sheet has the focus, as the source's radio item takes it, so a field that
    /// had it and goes doesn't keep it.
    fn pick_add_space_half(&mut self, join: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(a) = self.add_space.as_mut() {
            a.join = join;
            window.focus(&a.focus);
        }
        cx.notify();
    }

    /// handleCreate.
    fn create_space(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.add_space.as_mut() else { return };
        let Some(body) = new_space(a.name.read(cx).text(), a.description.read(cx).text()) else { return };
        if a.creating {
            return;
        }
        a.creating = true;
        a.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("POST", "/api/spaces", Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(_) => this.close_add_space(cx),
                Err(e) => {
                    if let Some(a) = this.add_space.as_mut() {
                        a.creating = false;
                        a.error = Some(crate::api::api_error(&e, &t("dialog_unknown_error")));
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// handleJoinSubmit: the code in what was typed; the sheet closes and Join a Space opens on it.
    fn preview_invite(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.add_space.as_ref() else { return };
        let Some(code) = extract_code(a.code.read(cx).text()).filter(|c| !c.is_empty()) else { return };
        let back = self.add_space.take().and_then(|a| a.back);
        let focus = cx.focus_handle();
        self.focus_soon = Some(focus.clone());
        self.join_invite = Some(JoinInvite { code, invite: None, loading: true, joining: false, load_error: None, join_error: None, focus, back });
        self.load_invite(cx);
    }

    /// loadPreview: the invite's Space, or why it can't be shown.
    fn load_invite(&mut self, cx: &mut Context<Self>) {
        let Some(j) = self.join_invite.as_mut() else { return };
        let code = j.code.clone();
        let Some(segment) = code_segment(&code) else {
            j.loading = false;
            j.load_error = Some(t("error_invite_gone"));
            cx.notify();
            return;
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("GET", &format!("/api/invites/{segment}"), None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                // A preview another code asked for is that code's.
                let Some(j) = this.join_invite.as_mut().filter(|j| j.code == code) else { return };
                j.loading = false;
                match res.and_then(|v| Ok(serde_json::from_value::<InviteInfo>(v)?)) {
                    Ok(info) => j.invite = Some(info),
                    Err(e) => j.load_error = Some(crate::api::api_error(&e, &t("people_invite_not_found"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// handleJoin: joins the Space, which comes with the gateway's SPACE_CREATE, and closes; a refusal says why.
    fn accept_invite(&mut self, cx: &mut Context<Self>) {
        let Some(j) = self.join_invite.as_mut() else { return };
        if j.joining {
            return;
        }
        let code = j.code.clone();
        j.join_error = None;
        let Some(segment) = code_segment(&code) else {
            j.join_error = Some(t("error_invite_gone"));
            cx.notify();
            return;
        };
        j.joining = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("POST", &format!("/api/invites/{segment}/join"), None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(j) = this.join_invite.as_mut().filter(|j| j.code == code) else { return };
                match res {
                    Ok(_) => this.close_join_invite(cx),
                    Err(e) => {
                        j.joining = false;
                        j.join_error = Some(crate::api::api_error(&e, &t("people_join_failed")));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn close_join_invite(&mut self, cx: &mut Context<Self>) {
        if let Some(back) = self.join_invite.take().and_then(|j| j.back) {
            self.focus_soon = Some(back);
        }
        cx.notify();
    }

    pub(crate) fn add_space_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let a = self.add_space.as_ref()?;
        let th = theme(cx).clone();
        // FIELD_LABEL, over its field.
        let label = |words: AnyElement| div().text_size(px(12.)).line_height(px(16.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(words);
        let labelled = |words: AnyElement, field: gpui::Div| div().flex().flex_col().gap(px(6.)).child(label(words)).child(field);
        // ui/Segmented, as wide as the sheet's body by its share: at the body's width in pixels the card's min-content
        // width was its own, and Taffy took that layout's height for the card's, its wrapping foot a line per button.
        let view = cx.entity().downgrade();
        let halves = [(t("people_add_space_tab_create"), !a.join), (t("people_add_space_tab_join"), a.join)];
        let segmented = crate::settings::app_media::segmented("add-space-half", &halves, relative(1.), move |i, window, cx| {
            let _ = view.update(cx, |this, cx| this.pick_add_space_half(i == 1, window, cx));
        }, cx);
        let mut body = div().track_focus(&a.focus).flex().flex_col().gap(px(12.)).child(segmented);
        let go = if a.join {
            body = body.child(labelled(t("people_add_space_code_label").into_any_element(), ui::field(&a.code, false, false, None, window, cx).font_family(faces::MONO).text_size(px(13.))));
            let empty = a.code.read(cx).text().trim().is_empty();
            ui::button("add-space-preview", t("people_add_space_preview"), Variant::Primary, Size::Md, empty, cx).on_click(cx.listener(|this, _, _, cx| this.preview_invite(cx)))
        } else {
            // The name's label says it's required, its star in the danger's ink.
            let name_label = t("people_add_space_name_label");
            let star = name_label.len() + 1..name_label.len() + 2;
            let required = StyledText::new(format!("{name_label} *")).with_highlights([(star, HighlightStyle { color: Some(th.c.danger), ..Default::default() })]);
            // The description's says it's optional, in the regular weight.
            let optional = crate::settings::recipes::rich_text(&t("people_add_space_description_label"), FontWeight::NORMAL, None);
            body = body
                .child(labelled(required.into_any_element(), ui::field(&a.name, false, false, None, window, cx)))
                .child(labelled(optional.into_any_element(), ui::field(&a.description, false, false, None, window, cx)))
                // FIELD_ERROR, under them.
                .when_some(a.error.clone(), |d, error| d.child(div().text_size(px(12.)).line_height(relative(1.35)).text_color(th.c.danger).child(error)));
            let empty = a.name.read(cx).text().trim().is_empty();
            let words = if a.creating { t("people_add_space_creating") } else { t("people_add_space_create") };
            ui::button("add-space-create", words, Variant::Primary, Size::Md, a.creating || empty, cx).on_click(cx.listener(|this, _, _, cx| this.create_space(cx)))
        };
        let cancel = ui::button("add-space-cancel", t("dialog_cancel"), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| this.close_add_space(cx)));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: t("people_add_space_title").into(),
                    description: Some(t("people_add_space_description").into()),
                    body: vec![body.into_any_element()],
                    foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), go.into_any_element()],
                    width: ADD_SPACE_WIDTH,
                    lead: None,
                    close_outside: true,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| this.close_add_space(cx));
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }

    pub(crate) fn join_invite_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let j = self.join_invite.as_ref()?;
        let th = theme(cx).clone();
        let mut body = div().track_focus(&j.focus).flex().flex_col().gap(px(12.));
        if j.loading {
            // spinnerClass("lg"), in the second ink.
            body = body.child(div().py(px(32.)).flex().items_center().justify_center().child(ui::spinner("join-invite-loading", 24., mix_alpha(th.c.ink2, 0.25), th.c.ink2)));
        } else if let Some(error) = j.load_error.clone() {
            body = body.child(div().py(px(24.)).text_center().text_size(px(13.)).text_color(th.c.danger).child(error));
        } else if let Some(invite) = j.invite.clone() {
            let initial = invite.space_name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            let count = tv("people_join_member_count", &[("count", invite.member_count.into())]);
            // The Space's preview.
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .p(px(12.))
                    .rounded(px(16.))
                    .bg(th.c.card)
                    .shadow(th.shadow.raised.clone())
                    .child(div().size(px(56.)).flex_none().flex().items_center().justify_center().rounded(px(15.)).bg(th.c.chosen).text_color(th.c.chosen_ink).text_size(px(20.)).line_height(px(28.)).font_weight(FontWeight::BOLD).child(initial))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(invite.space_name.clone()))
                            .when(!invite.description.is_empty(), |d| d.child(div().mt(px(2.)).truncate().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(invite.description.clone())))
                            .child(
                                div()
                                    .mt(px(4.))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().size(px(8.)).flex_none().rounded_full().bg(th.c.alive))
                                    .child(div().text_size(px(12.)).line_height(px(16.)).text_color(th.c.ink2).child(count)),
                            ),
                    ),
            );
            // ERROR_NOTE: a refusal, a tinted block.
            if let Some(error) = j.join_error.clone() {
                body = body.child(div().px(px(12.)).py(px(8.)).rounded(px(11.)).bg(mix_alpha(th.c.danger, 0.1)).text_size(px(13.)).line_height(relative(1.35)).text_color(th.c.danger).child(error));
            }
            let joining = j.joining;
            let cancel = ui::button("join-invite-cancel", t("dialog_cancel"), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| this.close_join_invite(cx)));
            let accept = ui::button("join-invite-accept", if joining { t("people_join_joining") } else { t("people_join_accept") }, Variant::Primary, Size::Md, joining, cx).on_click(cx.listener(|this, _, _, cx| this.accept_invite(cx)));
            body = body.child(div().mt(px(4.)).flex().items_center().justify_end().gap(px(8.)).child(cancel).child(accept));
        }
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts { title: t("people_join_title").into(), description: None, body: vec![body.into_any_element()], foot: vec![], width: JOIN_WIDTH, lead: None, close_outside: true },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| this.close_join_invite(cx));
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_read_from_a_link_a_path_a_fragment_or_the_text_itself() {
        let code = |s: &str| extract_code(s);
        assert_eq!(code("  abc123  "), Some("abc123".into()));
        assert_eq!(code("https://duvet.chat/invite?code=abc123"), Some("abc123".into()));
        assert_eq!(code("invite?code=abc123"), Some("abc123".into()));
        // A link's code is decoded, up to its next field, its fragment or a space.
        assert_eq!(code("https://duvet.chat/invite.html?ref=x&code=a%20b%2Fc&utm=1#top"), Some("a b/c".into()));
        assert_eq!(code("?code=caf%C3%A9 and more"), Some("café".into()));
        // A path's code stays as it is.
        assert_eq!(code("https://duvet.chat/invite/abc%20d?x=1"), Some("abc%20d".into()));
        assert_eq!(code("https://duvet.chat/invite/abc123/"), Some("abc123".into()));
        // A link's code=, wherever it is, comes first.
        assert_eq!(code("https://duvet.chat/invite/abc?code=xyz"), Some("xyz".into()));
        assert_eq!(code("https://duvet.chat/#invite:a%21b"), Some("a!b".into()));
        // Nothing after code= or /invite/ is no code there: the text is taken whole.
        assert_eq!(code("?code="), Some("?code=".into()));
        assert_eq!(code("https://duvet.chat/invite?xcode=abc"), Some("https://duvet.chat/invite?xcode=abc".into()));
        assert_eq!(code("   "), Some(String::new()));
        // An escape that doesn't decode is decodeURIComponent's URIError: Preview does nothing.
        for bad in ["?code=%", "?code=%zz", "?code=%E0%A4%A", "?code=%+1", "?code=%C3", "#invite:%FF"] {
            assert_eq!(code(bad), None, "{bad}");
        }
    }

    // lib/api/invites.test.ts: an invite's code goes into the path as one segment, whatever it holds, and one that
    // can't be a segment is no invite.
    #[test]
    fn a_code_is_one_segment_of_the_path_or_no_invite() {
        assert_eq!(code_segment("../users/@me?x=1#y").as_deref(), Some("..%2Fusers%2F%40me%3Fx%3D1%23y"));
        assert_eq!(code_segment("..\\..\\spaces").as_deref(), Some("..%5C..%5Cspaces"));
        assert_eq!(code_segment("abc-123_X.~!*'()").as_deref(), Some("abc-123_X.~!*'()"));
        for gone in ["", ".", ".."] {
            assert_eq!(code_segment(gone), None, "{gone:?}");
        }
        assert_eq!(t("error_invite_gone"), "This invite link doesn't exist or has expired");
    }

    #[test]
    fn a_space_takes_its_name_trimmed_and_a_description_only_when_there_is_one() {
        assert_eq!(new_space("   ", "About"), None);
        assert_eq!(new_space(" Club ", "   "), Some(serde_json::json!({ "name": "Club" })));
        assert_eq!(new_space(" Club ", " Cozy "), Some(serde_json::json!({ "name": "Club", "description": "Cozy" })));
    }

    #[test]
    fn an_invite_reads_as_the_api_sends_it() {
        let v = serde_json::json!({ "code": "abc", "space_id": "s1", "space_name": "Club", "description": "", "member_count": 3 });
        assert_eq!(serde_json::from_value::<InviteInfo>(v).unwrap(), InviteInfo { space_name: "Club".into(), description: String::new(), member_count: 3 });
        let count = |n: i64| tv("people_join_member_count", &[("count", n.into())]);
        assert_eq!((count(1), count(3)), ("1 member".to_string(), "3 members".to_string()));
    }

    // The three ways in: Create's Space row (create_chooser.rs's tests), the Spaces heading's «+» with its tip, and the
    // Join or create row of a sidebar with no Space.
    #[test]
    fn the_heading_and_join_or_create_open_it() {
        let sidebar = include_str!("sidebar.rs").replace("\r\n", "\n");
        let heading = &sidebar[sidebar.find(".child(t(\"shell_spaces\"))").unwrap()..];
        let plus = &heading[heading.find("ui::icon_button(\"join-or-create\", \"plus\", Size::Sm,").unwrap()..];
        let plus = &plus[..plus.find("),\n").unwrap()];
        assert!(plus.contains("this.open_add_space(window, cx)") && plus.contains(".tooltip(ui::tooltip::tip(t(\"shell_join_or_create_space\"), None)"));
        let row = &sidebar[sidebar.find(".id(\"join-space\")").unwrap()..];
        assert!(row[..row.find(".child(t(\"shell_join_or_create_space\"))").unwrap()].contains(".on_click(cx.listener(|this, _, window, cx| this.open_add_space(window, cx)))"));
        assert_eq!((t("people_add_space_title"), t("people_join_title")), ("Add a Space".to_string(), "Join a Space".to_string()));
    }

    // Its Segmented spans the body by its share, never by the body's width in pixels, at which the card came out 50 px
    // taller than what it holds (add_space_view says why).
    #[test]
    fn the_halves_span_the_body_by_its_share() {
        let src = include_str!("add_space.rs").replace("\r\n", "\n");
        let call = &src[src.find("app_media::segmented(\"add-space-half\"").unwrap()..];
        assert!(call.starts_with("app_media::segmented(\"add-space-half\", &halves, relative(1.),"));
    }
}
