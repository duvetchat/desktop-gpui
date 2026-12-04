//! CreateChooser.svelte (#771): what the user wants to make, one row each, from the sidebar's Create button or ⌘N /
//! Ctrl N. It only routes: Chat and Group open the new chat dialog, for one friend or for several, and Space opens Add
//! a Space (add_space.rs). It opens on its first row; the arrows, Home and End move between the rows, Enter or Space
//! picks one, Esc closes it, and the focus goes back where it was.
use gpui::{
    AnyElement, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};

use crate::i18n::t;
use crate::shell::AppView;
use crate::shell::new_chat::NewChatKind;
use crate::theme::{radius, theme};
use crate::ui;

/// CreateChoice: what the chooser offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateChoice {
    Chat,
    Group,
    Space,
}

/// The chooser's rows: what each makes, its name, its line, and its icon, the sidebar's own: the Chats filter's, a
/// group's mark and the Spaces filter's.
pub const CHOICES: [(CreateChoice, &str, &str, &str); 3] = [
    (CreateChoice::Chat, "shell_create_chat", "shell_create_chat_line", "message-circle"),
    (CreateChoice::Group, "shell_create_group", "shell_create_group_line", "users-round"),
    (CreateChoice::Space, "shell_create_space", "shell_create_space_line", "layout-grid"),
];

pub struct CreateChooser {
    /// The row with the focus.
    pub active: usize,
    /// Whether the keyboard moved it, or opened the chooser: only then does the row show the focus's outline, as a
    /// button's focus-visible.
    pub keyboard: bool,
    pub focus: FocusHandle,
    /// What had the focus as it opened, which has it back as it closes.
    pub back: Option<FocusHandle>,
}

/// listStep (lib/focus-wrap.ts): the row the arrows, Home and End move the focus to among `count`, from `at`; it stops
/// at both ends. None for any other key.
pub fn list_step(count: usize, at: usize, key: &str) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match key {
        "down" => Some((at + 1).min(count - 1)),
        "up" => Some(at.saturating_sub(1)),
        "home" => Some(0),
        "end" => Some(count - 1),
        _ => None,
    }
}

impl AppView {
    /// Opens the chooser on its first row: from Create's click, or from its keys (`keyboard`).
    pub(crate) fn open_create(&mut self, keyboard: bool, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        self.focus_soon = Some(focus.clone());
        self.create_chooser = Some(CreateChooser { active: 0, keyboard, focus, back: window.focused(cx) });
        cx.notify();
    }

    /// Closes it, the focus going back where it was as it opened.
    pub(crate) fn close_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(back) = self.create_chooser.take().and_then(|c| c.back) {
            back.focus(window);
        }
        cx.notify();
    }

    /// A row picked: the chooser closes, then its dialog opens.
    fn create_what(&mut self, choice: CreateChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.close_create(window, cx);
        match choice {
            CreateChoice::Chat => self.open_new_chat(NewChatKind::Chat, cx),
            CreateChoice::Group => self.open_new_chat(NewChatKind::Group, cx),
            CreateChoice::Space => self.open_add_space(window, cx),
        }
    }

    pub(crate) fn create_chooser_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chooser = self.create_chooser.as_ref()?;
        let th = theme(cx).clone();
        let (active, keyboard) = (chooser.active, chooser.keyboard);
        let mut rows = div()
            .track_focus(&chooser.focus)
            .flex()
            .flex_col()
            .gap(px(2.))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let key = ev.keystroke.key.as_str();
                let Some(c) = this.create_chooser.as_mut() else { return };
                if key == "enter" || key == "space" {
                    let choice = CHOICES[c.active].0;
                    this.create_what(choice, window, cx);
                } else if let Some(to) = list_step(CHOICES.len(), c.active, key) {
                    c.active = to;
                    c.keyboard = true;
                    cx.notify();
                } else {
                    // Esc goes on to the sheet, which closes it.
                    return;
                }
                cx.stop_propagation();
            }));
        for (i, (choice, label, line, glyph)) in CHOICES.into_iter().enumerate() {
            let (hover, accent) = (th.c.hover, th.c.accent);
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("create-{label}")))
                    .relative()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .p(px(8.))
                    .rounded(radius::ROW)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    // FOCUS_RING: the accent's 2 px outline, 2 px out.
                    .when(keyboard && i == active, |d| d.child(div().absolute().top(px(-4.)).left(px(-4.)).right(px(-4.)).bottom(px(-4.)).rounded(radius::ROW + px(4.)).border(px(2.)).border_color(accent)))
                    .on_click(cx.listener(move |this, _, window, cx| this.create_what(choice, window, cx)))
                    // iconTileClass("lg"): 34 px, the secondary fill under the accent's glyph.
                    .child(div().size(px(34.)).flex_none().flex().items_center().justify_center().rounded(radius::TILE).bg(th.c.secondary_fill).child(ui::lucide(glyph, 18., th.c.accent_text)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(13.5)).line_height(relative(1.2)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(t(label)))
                            .child(div().text_size(px(12.5)).line_height(relative(1.3)).text_color(th.c.ink2).child(t(line))),
                    ),
            );
        }
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts { title: t("shell_create_title").into(), description: None, body: vec![rows.into_any_element()], foot: vec![], width: 400., lead: None, close_outside: true },
                move |window, cx| {
                    let _ = view.update(cx, |this, cx| this.close_create(window, cx));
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

    // The arrows, Home and End reach each of the three rows, Space the last, and stop at both ends.
    #[test]
    fn the_arrows_home_and_end_move_between_the_rows_and_stop_at_both_ends() {
        let n = CHOICES.len();
        assert_eq!(n, 3);
        assert_eq!(list_step(n, 0, "down"), Some(1));
        assert_eq!(list_step(n, 1, "down"), Some(2));
        assert_eq!(list_step(n, 2, "down"), Some(2));
        assert_eq!(list_step(n, 2, "up"), Some(1));
        assert_eq!(list_step(n, 0, "up"), Some(0));
        assert_eq!(list_step(n, 2, "home"), Some(0));
        assert_eq!(list_step(n, 0, "end"), Some(2));
        assert_eq!(list_step(n, 0, "a"), None);
        assert_eq!(list_step(0, 0, "down"), None);
    }

    // desktop#771: the chooser asks what to make, one row each, and only routes: Chat to the new chat dialog for one
    // friend, Group to it for several, Space to Add a Space.
    #[test]
    fn it_asks_what_to_make_and_routes_each_row_to_its_dialog() {
        assert_eq!(t("shell_create_title"), "What do you want to create?");
        let rows: Vec<_> = CHOICES.iter().map(|(choice, label, line, glyph)| (*choice, t(label), t(line), *glyph)).collect();
        assert_eq!(
            rows,
            vec![
                (CreateChoice::Chat, "Chat".to_string(), "A direct message with a friend".to_string(), "message-circle"),
                (CreateChoice::Group, "Group".to_string(), "A chat with several friends".to_string(), "users-round"),
                (CreateChoice::Space, "Space".to_string(), "Create your own, or join one with an invite".to_string(), "layout-grid"),
            ]
        );
        let src = include_str!("create_chooser.rs").replace("\r\n", "\n");
        let what = &src[src.find("fn create_what(").unwrap()..];
        let what = &what[..what.find("\n    }\n").unwrap()];
        assert!(what.contains("CreateChoice::Chat => self.open_new_chat(NewChatKind::Chat, cx),"));
        assert!(what.contains("CreateChoice::Group => self.open_new_chat(NewChatKind::Group, cx),"));
        assert!(what.contains("CreateChoice::Space => self.open_add_space(window, cx),"));
    }
}
