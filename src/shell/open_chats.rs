//! SpaceNav's Open section (#341): with the open chats set to a vertical list (Settings → Appearance), the focused
//! pane's tabs are listed on top of the spaces column, in place of the title line's tabs. A row opens its chat, says
//! what it is or who's typing there, shows its mentions, closes from its ×, drags into a pane as a room's row does or
//! onto another row, whose place it takes, and has its tab's menu (OpenChatMenuItems, sidebar_menus.rs:
//! MenuOf::OpenChat).
use gpui::{
    Context, Div, FontWeight, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div,
    prelude::*, px, relative,
};

use crate::i18n::t;
use crate::shell::AppView;
use crate::shell::pane::{self, PaneLeaf, PaneNode, Tab};
use crate::shell::panes::{icon_of, news_of};
use crate::shell::prefs::chip_count;
use crate::shell::room_drag::{ChatDrag, RoomDragView};
use crate::shell::sidebar::{chip, section_head};
use crate::store::state::State;
use crate::theme::theme;
use crate::ui::{self, Size, focus::FocusStop};

/// dropTabOn: the tabs once `from` is dropped on `on`, whose place it takes (after it from above, before it from
/// below); none when it's dropped on itself, or either went meanwhile.
fn dropped_on(tabs: &[Tab], from: &str, on: &str) -> Option<Vec<Tab>> {
    if from == on {
        return None;
    }
    let i = tabs.iter().position(|t| t.channel_id == from)?;
    let j = tabs.iter().position(|t| t.channel_id == on)?;
    // moved_tabs counts its gap before the tab leaves, so a place further down is the gap after the target.
    pane::moved_tabs(tabs, i, if j > i { j + 1 } else { j })
}

/// An open chat's second line: who's typing there, else a conversation's kind (a group, or a direct message for any
/// other) or a room's Space.
fn chat_line(tab: &Tab, st: &State, now: u128) -> String {
    let typing = crate::shell::typing::typing_sentence(&crate::shell::typing::typers_at(st, &tab.channel_id, now));
    typing.unwrap_or_else(|| {
        if !tab.is_conversation() {
            st.space(&tab.space_id).map(|s| s.name.clone()).unwrap_or_default()
        } else if st.conversations.iter().any(|c| c.id == tab.channel_id && c.kind == 2) {
            t("shell_chat_kind_group")
        } else {
            t("shell_chat_kind_dm")
        }
    })
}

impl AppView {
    /// The Open section, only while the open chats are a vertical list: its head, a line while the focused pane has no
    /// tab, then a row for each, in the tabs' order.
    pub(super) fn open_chats_section(&mut self, st: &State, cx: &mut Context<Self>) -> Option<Div> {
        if self.layout.open_chats != "vertical" {
            return None;
        }
        let th = theme(cx).clone();
        let tabs = pane::find_leaf(&self.root, &self.focused).map(|l| l.tabs.clone()).unwrap_or_default();
        // None while the Friends view shows, as no tab is the one shown then.
        let active_id = self.active_channel();
        let dragging = crate::shell::room_drag::current(cx).filter(|d| d.listed).map(|d| d.room);
        let now = crate::common::now_ms();
        let mut list = div().flex().flex_col().gap(px(1.));
        for tab in &tabs {
            let id = tab.channel_id.clone();
            let active = active_id.as_deref() == Some(id.as_str());
            let (news, mentions) = news_of(tab, st);
            let unread = !active && news;
            let title = pane::tab_title(tab, &st.conversations, st.me());
            let group = SharedString::from(format!("open-row-{id}"));
            let hover = th.c.sb_hover;
            // The data a room's drag carries, so a pane takes it as a chat to open; `listed`, so another row takes it
            // as one of its own to move.
            let drag = ChatDrag { space: tab.space_id.clone(), room: id.clone(), name: title.clone(), category: false, reorder: false, tab: Some(tab.clone()), source_leaf: None, listed: true };
            let (open, on, menu, close) = (id.clone(), id.clone(), id.clone(), id.clone());
            list = list.child(
                div()
                    .id(SharedString::from(format!("open-{id}")))
                    .group(group.clone())
                    .relative()
                    .child(crate::shell::keyboard::jump_spot({
                        let id = id.clone();
                        move |this, _, cx| this.activate_tab(&id, cx)
                    }))
                    .h(px(44.))
                    .w_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pl(px(8.))
                    .pr(px(32.))
                    .rounded(px(12.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(th.c.accent_tint))
                    .when(!active, |d| d.hover(move |s| s.bg(hover)))
                    .when(dragging.as_deref() == Some(id.as_str()), |d| d.opacity(0.4))
                    .on_drag(drag, |d, _, _, cx| {
                        crate::shell::room_drag::started(d);
                        cx.new(|_| RoomDragView { name: d.name.clone().into(), category: false })
                    })
                    // Only a row of the list moves here: anything else dropped on it does nothing, as before a drop.
                    .on_drop(cx.listener(move |this, d: &ChatDrag, _, cx| {
                        if d.listed {
                            this.drop_listed(&d.room, &on, cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.activate_tab(&open, cx)))
                    .child(div().size(px(28.)).flex_none().flex().items_center().justify_center().child(icon_of(tab, if tab.is_conversation() { 22. } else { 15. }, false, st, &th)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .line_height(relative(1.25))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.5))
                                    .text_color(if active || unread { th.c.ink } else { th.c.ink2 })
                                    .font_weight(if active || unread { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                    .child(title),
                            )
                            .child(div().truncate().text_size(px(11.5)).text_color(th.c.ink2).child(chat_line(tab, st, now))),
                    )
                    // Under the pointer the chip gives way to the ×. GPUI applies a hover's style only as it paints, after
                    // the layout, so the chip goes unseen where the source takes it out (hidden).
                    .when(mentions > 0 && !active, |d| d.child(chip(chip_count(mentions), th.c.accent, th.c.on_accent).group_hover(group.clone(), |s| s.invisible())))
                    .child(
                        div().absolute().top_0().bottom_0().right(px(6.)).flex().items_center().child(
                            ui::icon_button(
                                SharedString::from(format!("open-close-{id}")),
                                "x",
                                Size::Sm,
                                false,
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    // Not the row's click too, which would show the chat it closes.
                                    cx.stop_propagation();
                                    this.close_tabs(std::slice::from_ref(&close), cx);
                                }),
                                cx,
                            )
                            // Unseen, not hidden, so that Tab reaches it, and shown while it has the focus.
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .focus(|s| s.opacity(1.)),
                        ),
                    )
                    .focus_stop(px(12.), None)
                    .ring_inside(px(0.))
                    .menu(cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_sidebar_menu(crate::shell::sidebar_menus::MenuOf::OpenChat(menu.clone()), crate::ui::floating::Anchor::pointer(ev.position), cx);
                    })),
            );
        }
        Some(
            div()
                .flex()
                .flex_col()
                .child(section_head(t("shell_open_section"), &th))
                .when(tabs.is_empty(), |d| d.child(div().px(px(10.)).py(px(4.)).text_color(th.c.ink2).text_size(px(13.)).child(t("shell_open_chats_empty"))))
                .child(list),
        )
    }

    /// dropTabOn: a row of the list dropped on another takes its place among the focused pane's tabs.
    fn drop_listed(&mut self, from: &str, on: &str, cx: &mut Context<Self>) {
        let Some(tabs) = pane::find_leaf(&self.root, &self.focused).and_then(|l| dropped_on(&l.tabs, from, on)) else { return };
        let focused = self.focused.clone();
        let root = pane::update_leaf(&self.root, &focused, &|l| PaneNode::Leaf(PaneLeaf { tabs: tabs.clone(), ..l.clone() }));
        self.set_panes(root, focused, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Conversation, Space};
    use crate::store::state::{TYPING_TIMEOUT_MS, Typer};

    fn room(id: &str, space: &str) -> Tab {
        Tab { channel_id: id.into(), channel_name: id.into(), channel_type: "text".into(), space_id: space.into(), kind: None }
    }

    fn conversation(id: &str) -> Tab {
        Tab { channel_type: "conversation".into(), space_id: String::new(), kind: Some("conversation".into()), ..room(id, "") }
    }

    // #341: with the open chats a vertical list, the focused pane's tabs leave the title line, New tab aside, for the
    // column's Open section. A row dropped on another takes its place; each says who's typing there, else what it is;
    // its menu is its tab's without what would do nothing (OpenChatMenuItems).
    #[test]
    fn the_open_list_moves_a_chat_onto_another_and_says_what_each_is() {
        let tabs = [room("a", "s"), room("b", "s"), room("c", "s"), room("d", "s")];
        let order = |from: &str, on: &str| dropped_on(&tabs, from, on).map(|moved| moved.iter().map(|tab| tab.channel_id.as_str()).collect::<String>());
        assert_eq!(order("a", "c").as_deref(), Some("bcad"));
        assert_eq!(order("d", "b").as_deref(), Some("adbc"));
        assert_eq!(order("c", "d").as_deref(), Some("abdc"));
        assert_eq!(order("b", "a").as_deref(), Some("bacd"));
        assert_eq!(order("b", "b"), None);
        assert_eq!(order("x", "b"), None);
        assert_eq!(order("b", "x"), None);

        let mut st = State::default();
        st.spaces.push(Space { id: "s".into(), name: "Home".into(), ..Default::default() });
        st.conversations.push(Conversation { id: "g".into(), kind: 2, ..Default::default() });
        st.conversations.push(Conversation { id: "dm".into(), kind: 1, ..Default::default() });
        assert_eq!(chat_line(&room("a", "s"), &st, 0), "Home");
        assert_eq!(chat_line(&room("a", "gone"), &st, 0), "");
        assert_eq!(chat_line(&conversation("g"), &st, 0), t("shell_chat_kind_group"));
        assert_eq!(chat_line(&conversation("dm"), &st, 0), t("shell_chat_kind_dm"));
        assert_eq!(chat_line(&conversation("unknown"), &st, 0), t("shell_chat_kind_dm"));
        st.typing.insert("g".into(), vec![Typer { user_id: "u".into(), name: "Ana".into(), recording: false, at: 1000 }]);
        let typing = chat_line(&conversation("g"), &st, 2000);
        assert!(typing.contains("Ana"), "{typing}");
        assert_eq!(chat_line(&conversation("g"), &st, 1000 + TYPING_TIMEOUT_MS), t("shell_chat_kind_group"));

        let src = |s: &str| s.replace("\r\n", "\n");
        let panes = src(include_str!("panes.rs"));
        assert!(panes.contains("if self.layout.open_chats == \"vertical\" { vec![new_tab] } else { vec![bar.into_any_element(), new_tab] }"));
        let sidebar = src(include_str!("sidebar.rs"));
        assert!(sidebar.contains("rows = rows.children(self.open_chats_section(&st, cx));"));
        let menus = src(include_str!("sidebar_menus.rs"));
        let open = &menus[menus.find("MenuOf::OpenChat(channel) => {").unwrap()..menus.find("MenuOf::StripTab(channel) => {").unwrap()];
        assert!(!open.contains("hide-tabs") && !open.contains("close_keys") && !open.contains("shell_no_other_tabs"));
        assert!(open.contains("} else if !tab_menu.split_with.is_empty() {") && open.contains("if !ids.is_empty() {"));
        assert!(open.find("\"split-chat\"").unwrap() < open.find("\"close\"").unwrap() && open.find("\"close\"").unwrap() < open.find("\"close-all\"").unwrap());
    }
}
