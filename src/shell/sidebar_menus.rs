//! The spaces column's menus (SpaceMenuItems, ChannelsSidebar's room and category menus, ChatMenuItems) with
//! NotificationSubmenu, and the dialogs they open: ChannelsSidebar's Create room and Delete room, and Leave Space. A
//! Space's menu is the same from its … button and a right click on its row. A pane's title and an empty pane's recent
//! chats, and the user's own row (StatusMenu's right-click) have theirs here too (#753), as they share the column's
//! items and its submenu, and so do the title line's tabs (TabBar's menu) and the Open list's chats.
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, ClipboardItem, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::i18n::{t, tv};
use crate::model::{ROOM_CATEGORY, ROOM_TEXT, ROOM_VOICE};
use crate::permissions::{flag, has_permission};
use crate::shell::AppView;
use crate::shell::pane::OpenHow;
use crate::store::store;
use crate::theme::theme;
use crate::ui::floating::Anchor;
use crate::ui::{self, Size, Variant, menu, select, text_input::TextInput, toast::Kind};

/// What a column menu is about. A room's mention in a message's text has the room's menu too (MessagePartItems, #445):
/// Open room, Open in new tab, Open beside, Copy room ID and its notifications.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuOf {
    Space(String),
    Room { space: String, room: String },
    Conversation(String),
    Mention { space: String, room: String },
    /// A recent chat of an empty pane (`leaf`): the chats' row menu, without its keys, opening from that pane.
    RecentChat { conversation: String, leaf: String },
    /// A pane's title (its leaf): the pane's More, then the room's own items, or a group's.
    PaneTitle(String),
    /// One of the focused pane's tabs in the title line's strip, by its chat's ID: its tab's menu (TabBar's).
    StripTab(String),
    /// One of the focused pane's tabs in the column's Open list (#341), by its chat's ID: its tab's menu, but what would
    /// do nothing (OpenChatMenuItems).
    OpenChat(String),
    /// The user's own row: the statuses as a choice, the custom status, Change display name, Copy user ID and Settings.
    Me,
}

pub struct SidebarMenu {
    pub of: MenuOf,
    /// Where it opens: at the pointer, or under a Space's … button.
    pub at: Anchor,
    /// Its submenu is open: Notifications, or a strip tab's or an open chat's Split with.
    pub sub_open: bool,
}


/// ChannelsSidebar's Create room: its kind, its category (a category has none) and its name.
pub struct CreateRoom {
    pub space: String,
    pub kind: u8,
    pub category: Option<String>,
    pub name: Entity<TextInput>,
    pub creating: bool,
    /// Which of its selects is open: "type" or "category".
    pub open_select: Option<&'static str>,
    pub type_field: Rc<Cell<Bounds<Pixels>>>,
    pub category_field: Rc<Cell<Bounds<Pixels>>>,
}

impl AppView {
    pub(crate) fn open_sidebar_menu(&mut self, of: MenuOf, at: Anchor, cx: &mut Context<Self>) {
        self.message_menu = None;
        self.member_menu = None;
        self.default_menu = None;
        self.context_menu = None;
        self.sidebar_menu = Some(SidebarMenu { of, at, sub_open: false });
        cx.notify();
    }

    /// A chat of an empty pane's recent ones, from its menu: in a new tab or beside, from that pane, as the sidebar's
    /// chats open from the focused one (openConversationTab, in the pane that has it open already).
    fn open_conversation_from(&mut self, conversation: &str, leaf: Option<&str>, how: OpenHow, cx: &mut Context<Self>) {
        if let Some(leaf) = leaf.filter(|l| crate::shell::pane::find_leaf(&self.root, l).is_some()) {
            self.focused = leaf.to_string();
        }
        self.open_conversation(conversation, how, cx);
    }

    /// ChannelsSidebar's openServerSettings: the Space's settings (ServerSettings, phase 6's sheet).
    pub(crate) fn open_space_settings(&mut self, space: &str, cx: &mut Context<Self>) {
        self.open_space_settings_screen(space, cx);
    }

    fn close_sidebar_menu(&mut self, cx: &mut Context<Self>) {
        self.sidebar_menu = None;
        cx.notify();
    }

    /// NotificationSubmenu's choice: Default clears the user's own level; the levels change once the API's
    /// NOTIFICATION_SETTINGS_UPDATE comes back.
    fn choose_level(&mut self, target: String, kind: u8, level: Option<u8>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let path = format!("/api/users/@me/notification-settings/{target}");
            let res = cx
                .background_spawn(async move {
                    match level {
                        Some(l) => crate::api::request("PUT", &path, Some(&serde_json::json!({ "target_type": kind, "level": l })), crate::api::ANSWER_MS),
                        None => crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS),
                    }
                })
                .await;
            if let Err(e) = res {
                let _ = this.update(cx, |this, cx| this.toast(crate::api::api_error(&e, &t("shell_notify_change_failed")), Kind::Error, cx));
            }
        })
        .detach();
    }

    /// spaceReadAll: every room of the Space with news read, up to the newest message known there.
    fn mark_all_read(&mut self, space_id: &str, cx: &mut Context<Self>) {
        let acks = store(cx).update(cx, |s, cx| {
            let st = s.state_mut();
            let Some(sp) = st.space(space_id).cloned() else { return vec![] };
            let mut acks = vec![];
            for r in sp.rooms.iter().filter(|r| r.kind == ROOM_TEXT) {
                if !st.unread_rooms.contains(&r.id) && st.mention_counts.get(&r.id).copied().unwrap_or(0) == 0 {
                    continue;
                }
                st.unread_rooms.remove(&r.id);
                st.mention_counts.remove(&r.id);
                let listed = st.room_messages.get(&r.id).and_then(|l| l.messages.iter().rev().find(|m| !m.is_pending()).map(|m| m.id.clone()));
                let newest = [st.newest_known.get(&r.id).cloned(), listed].into_iter().flatten().max().unwrap_or_default();
                if newest.is_empty() {
                    continue;
                }
                if st.last_read_rooms.get(&r.id).is_none_or(|l| *l < newest) {
                    st.last_read_rooms.insert(r.id.clone(), newest.clone());
                }
                acks.push((r.id.clone(), newest));
            }
            cx.notify();
            acks
        });
        // The lines the panes kept of those rooms go, read up to their newest messages now.
        self.drop_read_lines(cx);
        cx.background_spawn(async move {
            for (room, id) in acks {
                if let Err(e) = crate::api::request("POST", &format!("/api/rooms/{room}/ack"), Some(&serde_json::json!({ "message_id": id })), crate::api::ANSWER_MS) {
                    log::warn!("[ack] network error: {e}");
                }
            }
        })
        .detach();
    }

    fn toggle_space_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.pins.spaces.iter().position(|p| p == id) {
            Some(i) => {
                self.pins.spaces.remove(i);
            }
            None => self.pins.spaces.push(id.to_string()),
        }
        crate::shell::prefs::save_pins(&self.pins);
        cx.notify();
    }

    fn toggle_chat_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.pins.chats.iter().position(|p| p == id) {
            Some(i) => {
                self.pins.chats.remove(i);
            }
            None => self.pins.chats.push(id.to_string()),
        }
        crate::shell::prefs::save_pins(&self.pins);
        cx.notify();
    }

    fn ask_leave_space(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        let path = format!("/api/spaces/{id}/members/@me");
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("dialog_error_fallback"))));
        self.confirm_action(tv("shell_space_leave_question", &[("name", name.into())]), t("shell_space_leave"), t("shell_space_leave_busy"), run, cx);
    }

    /// Delete room (or category): asked first; the question stays while it's being deleted.
    pub(crate) fn ask_delete_room(&mut self, space: String, room: String, name: String, category: bool, cx: &mut Context<Self>) {
        let path = format!("/api/spaces/{space}/rooms/{room}");
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || {
            Ok(match crate::api::request("DELETE", &path, None, crate::api::ANSWER_MS) {
                Ok(_) => None,
                Err(e) => Some((crate::api::api_error(&e, &t("shell_room_delete_failed")), Kind::Error)),
            })
        });
        let question: String = crate::i18n::rich(&tv("shell_room_delete_question", &[("name", name.into())])).into_iter().map(|p| match p {
            crate::i18n::Piece::Plain(s) | crate::i18n::Piece::Tag(_, s) => s,
        }).collect();
        self.confirm_action(question, t("shell_delete"), t("shell_delete"), run, cx);
        if let Some(c) = self.confirm.as_mut() {
            c.title = Some(if category { t("shell_category_delete") } else { t("shell_room_delete") });
        }
    }

    /// openCreateChannel: from the Space's menu with no category picked; from a category's + with that one, so the room
    /// is made in it.
    pub(crate) fn open_create_room(&mut self, space: &str, category: Option<String>, cx: &mut Context<Self>) {
        let name = cx.new(|cx| {
            let mut i = TextInput::new(cx, t("shell_room_name_placeholder"));
            i.set_max_len(64);
            i
        });
        cx.subscribe(&name, |this, _, ev: &crate::ui::text_input::InputEvent, cx| {
            if matches!(ev, crate::ui::text_input::InputEvent::Submitted) {
                this.create_room(cx);
            }
            cx.notify();
        })
        .detach();
        self.focus_when_drawn(&name, cx);
        self.create_room = Some(CreateRoom { space: space.to_string(), kind: 1, category, name, creating: false, open_select: None, type_field: Default::default(), category_field: Default::default() });
        cx.notify();
    }

    fn create_room(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.create_room.as_mut() else { return };
        let name = c.name.read(cx).text().trim().to_string();
        if name.is_empty() || c.creating {
            return;
        }
        c.creating = true;
        let mut body = serde_json::json!({ "name": name, "type": c.kind });
        if c.kind != 3 {
            if let Some(cat) = &c.category {
                body["parent_id"] = serde_json::Value::String(cat.clone());
            }
        }
        let path = format!("/api/spaces/{}/rooms", c.space);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("POST", &path, Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => this.create_room = None,
                    Err(e) => {
                        if let Some(c) = this.create_room.as_mut() {
                            c.creating = false;
                        }
                        this.toast(crate::api::api_error(&e, &t("shell_room_create_failed")), Kind::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn create_room_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.create_room.as_ref()?;
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let sp = st.space(&c.space).cloned()?;
        let mut cats: Vec<_> = sp.rooms.iter().filter(|r| r.kind == ROOM_CATEGORY).cloned().collect();
        cats.sort_by_key(|r| r.position);
        let (kind, category, open_select, type_field, category_field, name, creating) = (c.kind, c.category.clone(), c.open_select, c.type_field.clone(), c.category_field.clone(), c.name.clone(), c.creating);
        let kind_label = |k: u8| t(match k {
            2 => "shell_room_type_voice",
            3 => "shell_room_type_category",
            _ => "shell_room_type_text",
        });
        let label = |s: String| div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(s);
        let weak = cx.entity().downgrade();
        let toggle = move |which: &'static str, _: &mut Context<Self>| {
            let weak = weak.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(c) = this.create_room.as_mut() {
                        c.open_select = if c.open_select == Some(which) { None } else { Some(which) };
                    }
                    cx.notify();
                });
            }
        };
        let mut body = vec![div().flex().flex_col().gap(px(6.)).child(label(t("shell_room_type"))).child(select::select_field("room-type", kind_label(kind), type_field.clone(), false, toggle("type", cx), cx).w_full()).into_any_element()];
        if kind != 3 {
            let cat_name = category.as_ref().and_then(|id| cats.iter().find(|r| &r.id == id)).map(|r| r.name.clone()).unwrap_or_else(|| t("shell_room_category_none"));
            body.push(div().flex().flex_col().gap(px(6.)).child(label(t("shell_room_category"))).child(select::select_field("room-category", cat_name, category_field.clone(), false, toggle("category", cx), cx).w_full()).into_any_element());
        }
        body.push(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(label(t("shell_room_name")))
                // The icon 12 px from the field's edge (left-3 of its wrapper in the source), 11 from inside its border (#800).
                .child(ui::field(&name, false, false, None, window, cx).pl(px(36.)).child(div().absolute().left(px(11.)).top_0().bottom_0().flex().items_center().child(ui::lucide(if kind == 1 { "hash" } else { "volume-2" }, 15., th.c.ink2))))
                .into_any_element(),
        );
        let empty = name.read(cx).text().trim().is_empty();
        let cancel = ui::button("create-room-cancel", t("shell_cancel"), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| {
            this.create_room = None;
            cx.notify();
        }));
        let go = ui::button("create-room-go", t("shell_room_create"), Variant::Primary, Size::Md, empty || creating, cx).on_click(cx.listener(|this, _, _, cx| this.create_room(cx)));
        let view = cx.entity().downgrade();
        let sheet = ui::sheet::sheet(
            ui::sheet::SheetParts { title: t("shell_room_create").into(), description: None, body, foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), go.into_any_element()], width: 400., lead: None, close_outside: true },
            move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.create_room = None;
                    cx.notify();
                });
            },
            window,
            cx,
        )
        .into_any_element();
        // The open select's options, under its field.
        let options: Option<AnyElement> = open_select.map(|which| {
            let close = {
                let view = cx.entity().downgrade();
                move |_: &mut Window, cx: &mut gpui::App| {
                    let _ = view.update(cx, |this, cx| {
                        if let Some(c) = this.create_room.as_mut() {
                            c.open_select = None;
                        }
                        cx.notify();
                    });
                }
            };
            if which == "type" {
                let items = [1u8, 2, 3]
                    .into_iter()
                    .map(|k| {
                        menu::check_item(SharedString::from(format!("room-type-{k}")), None, kind_label(k), kind == k, cx.listener(move |this, _, _, cx| {
                            if let Some(c) = this.create_room.as_mut() {
                                c.kind = k;
                                c.open_select = None;
                            }
                            cx.notify();
                        }), cx)
                    })
                    .collect();
                select::select_menu(type_field.get(), items, None, None, close, cx)
            } else {
                let mut items = vec![menu::check_item("room-cat-none", None, t("shell_room_category_none"), category.is_none(), cx.listener(|this, _, _, cx| {
                    if let Some(c) = this.create_room.as_mut() {
                        c.category = None;
                        c.open_select = None;
                    }
                    cx.notify();
                }), cx)];
                for cat in &cats {
                    let id = cat.id.clone();
                    items.push(menu::check_item(SharedString::from(format!("room-cat-{}", cat.id)), None, cat.name.clone(), category.as_deref() == Some(cat.id.as_str()), cx.listener(move |this, _, _, cx| {
                        if let Some(c) = this.create_room.as_mut() {
                            c.category = Some(id.clone());
                            c.open_select = None;
                        }
                        cx.notify();
                    }), cx));
                }
                select::select_menu(category_field.get(), items, None, None, close, cx)
            }
        });
        Some(div().absolute().inset_0().child(sheet).children(options).into_any_element())
    }

    /// The column's open menu, at the pointer (a context menu flips to its left where the right has no room) or under
    /// a Space's … button.
    pub(crate) fn sidebar_menu_view(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.sidebar_menu.as_ref()?;
        let (of, at, sub_open) = (m.of.clone(), m.at, m.sub_open);
        let th = theme(cx).clone();
        let st = store(cx).read(cx).state.clone();
        let me = st.me().map(str::to_string);
        let mac = cfg!(target_os = "macos");
        let keys_tab = if mac { tv("keys_mac_click", &[("key", "⌘".into())]) } else { t("keys_ctrl_click") };
        let keys_beside = if mac { tv("keys_mac_click", &[("key", "⌥".into())]) } else { t("keys_alt_click") };
        let e = cx.entity().downgrade();
        // An item, its icon left out when it's "" (MenuItem without one); hovering it closes the submenu.
        let item = |id: &str, icon: &str, label: String, keys: Option<&str>, danger: bool, disabled: bool, run: Rc<dyn Fn(&mut AppView, &mut Window, &mut Context<AppView>)>, cx: &mut Context<AppView>| -> AnyElement {
            let (e2, e3) = (e.clone(), e.clone());
            div()
                .id(SharedString::from(format!("sbm-h-{id}")))
                .w_full()
                .on_hover(move |on, _, cx| {
                    if *on {
                        let _ = e3.update(cx, |this, cx| {
                            if let Some(m) = this.sidebar_menu.as_mut().filter(|m| m.sub_open) {
                                m.sub_open = false;
                                cx.notify();
                            }
                        });
                    }
                })
                .child(menu::menu_item(SharedString::from(format!("sbm-{id}")), Some(icon).filter(|i| !i.is_empty()), label, keys, danger, disabled, move |_, window, cx| {
                    let run = run.clone();
                    let _ = e2.update(cx, |this, cx| {
                        this.sidebar_menu = None;
                        run(this, window, cx);
                        cx.notify();
                    });
                }, cx))
                .into_any_element()
        };
        // What opens the menu's submenu, as hovering or pressing its trigger does.
        let open_sub = || {
            let e = e.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                let _ = e.update(cx, |this, cx| {
                    if let Some(m) = this.sidebar_menu.as_mut().filter(|m| !m.sub_open) {
                        m.sub_open = true;
                        cx.notify();
                    }
                });
            }
        };
        // What closes it, as ← in it does.
        let close_sub = || {
            let e = e.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                let _ = e.update(cx, |this, cx| {
                    if let Some(m) = this.sidebar_menu.as_mut().filter(|m| m.sub_open) {
                        m.sub_open = false;
                        cx.notify();
                    }
                });
            }
        };
        // NotificationSubmenu: Default (a Space's or a room's, falling back to `inherited`), then each level.
        let notifications = |target: String, kind: u8, inherited: Option<u8>, cx: &mut Context<AppView>| -> AnyElement {
            let own = st.notification_levels.get(&target).copied();
            let chosen: Option<u8> = own.or(if inherited.is_some() { None } else { Some(0) });
            let mut panel = vec![];
            if let Some(inh) = inherited {
                let case = ["all", "mentions", "nothing"].get(inh as usize).copied().unwrap_or("all");
                let tg = target.clone();
                panel.push(menu::check_item("notify-default", None, tv("shell_notify_default", &[("level", case.into())]), own.is_none(), cx.listener(move |this, _, _, cx| {
                    this.sidebar_menu = None;
                    if own.is_some() {
                        this.choose_level(tg.clone(), kind, None, cx);
                    }
                    cx.notify();
                }), cx));
            }
            for (level, key) in [(0u8, "shell_notify_all"), (1, "shell_notify_mentions"), (2, "shell_notify_nothing")] {
                let tg = target.clone();
                let picked = chosen == Some(level);
                panel.push(menu::check_item(SharedString::from(format!("notify-{level}")), None, t(key), picked, cx.listener(move |this, _, _, cx| {
                    this.sidebar_menu = None;
                    if !picked {
                        this.choose_level(tg.clone(), kind, Some(level), cx);
                    }
                    cx.notify();
                }), cx));
            }
            menu::sub_trigger("sbm-notify", Some("bell"), t("shell_notifications"), sub_open, panel, open_sub(), close_sub(), cx)
        };
        let mut items: Vec<AnyElement> = vec![];
        match &of {
            MenuOf::Space(id) => {
                let sp = st.space(id).cloned()?;
                let space_menu = crate::chat::context_menus::space_menu(Some(&sp), me.as_deref());
                let pinned = self.pins.spaces.contains(id);
                let i1 = id.clone();
                items.push(item("pin", if pinned { "pin-off" } else { "pin" }, if pinned { t("shell_unpin") } else { t("shell_pin_to_top") }, None, false, false, Rc::new(move |this, _, cx| this.toggle_space_pin(&i1, cx)), cx));
                let i2 = id.clone();
                items.push(item("settings", "settings", t("shell_space_settings"), None, false, false, Rc::new(move |this, _, cx| this.open_space_settings(&i2, cx)), cx));
                if space_menu.create_room {
                    let i3 = id.clone();
                    items.push(item("create-room", "plus", t("shell_room_create"), None, false, false, Rc::new(move |this, _, cx| this.open_create_room(&i3, None, cx)), cx));
                }
                let i4 = id.clone();
                items.push(item("read-all", "check-check", t("shell_mark_all_read"), None, false, false, Rc::new(move |this, _, cx| this.mark_all_read(&i4, cx)), cx));
                items.push(notifications(id.clone(), 0, Some(sp.default_notifications.unwrap_or(1)), cx));
                if space_menu.leave {
                    items.push(menu::menu_separator(cx));
                    let (i5, name) = (id.clone(), sp.name.clone());
                    items.push(item("leave", "log-out", t("shell_space_leave_item"), None, true, false, Rc::new(move |this, _, cx| this.ask_leave_space(i5.clone(), name.clone(), cx)), cx));
                }
            }
            MenuOf::Room { space, room } => {
                let sp = st.space(space).cloned()?;
                let r = sp.rooms.iter().find(|x| &x.id == room).cloned()?;
                let can_manage = has_permission(&sp, &r, flag::MANAGE_CHANNELS);
                let category = r.kind == ROOM_CATEGORY;
                if category {
                    let rid = room.clone();
                    items.push(item("copy-id", "copy", t("shell_room_copy_id"), None, false, false, Rc::new(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(rid.clone()))), cx));
                    if can_manage {
                        let (s1, r1) = (space.clone(), room.clone());
                        items.push(item("edit", "pencil", t("shell_category_edit"), None, false, false, Rc::new(move |this, _, cx| this.open_room_settings(&s1, &r1, cx)), cx));
                        items.push(menu::menu_separator(cx));
                        let (s2, r2, n2) = (space.clone(), room.clone(), r.name.clone());
                        items.push(item("delete", "trash-2", t("shell_category_delete"), None, true, false, Rc::new(move |this, _, cx| this.ask_delete_room(s2.clone(), r2.clone(), n2.clone(), true, cx)), cx));
                    }
                } else {
                    let can_join = r.kind != ROOM_VOICE || has_permission(&sp, &r, flag::JOIN_VOICE);
                    let (s1, r1) = (space.clone(), room.clone());
                    items.push(item("tab", "app-window", t("shell_open_in_new_tab"), Some(&keys_tab), false, !can_join, Rc::new(move |this, _, cx| this.open_room(&s1, &r1, OpenHow::Tab, cx)), cx));
                    let (s2, r2) = (space.clone(), room.clone());
                    items.push(item("beside", "columns-2", t("shell_open_beside"), Some(&keys_beside), false, !can_join, Rc::new(move |this, _, cx| this.open_room(&s2, &r2, OpenHow::Beside, cx)), cx));
                    items.push(menu::menu_separator(cx));
                    let rid = room.clone();
                    items.push(item("copy-id", "copy", t("shell_room_copy_id"), None, false, false, Rc::new(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(rid.clone()))), cx));
                    // The API creates an invite for CreateInvites in the room, overwrites included.
                    if has_permission(&sp, &r, flag::CREATE_INVITES) {
                        let (s3, r3, n3) = (space.clone(), room.clone(), r.name.clone());
                        items.push(item("invite", "link", t("shell_invite_people"), None, false, false, Rc::new(move |this, _, cx| this.open_invite(&s3, &r3, &n3, cx)), cx));
                    }
                    // Only text rooms hold messages to notify of; their default is their Space's level.
                    if r.kind == ROOM_TEXT {
                        let inherited = st.notification_levels.get(space).copied().unwrap_or(sp.default_notifications.unwrap_or(1));
                        items.push(notifications(room.clone(), 1, Some(inherited), cx));
                    }
                    if can_manage {
                        items.push(menu::menu_separator(cx));
                        let (s4, r4) = (space.clone(), room.clone());
                        items.push(item("settings", "settings", t("shell_room_settings"), None, false, false, Rc::new(move |this, _, cx| this.open_room_settings(&s4, &r4, cx)), cx));
                        let (s5, r5, n5) = (space.clone(), room.clone(), r.name.clone());
                        items.push(item("delete", "trash-2", t("shell_room_delete"), None, true, false, Rc::new(move |this, _, cx| this.ask_delete_room(s5.clone(), r5.clone(), n5.clone(), false, cx)), cx));
                    }
                }
            }
            MenuOf::Mention { space, room } => {
                let (sp, r) = crate::chat::context_menus::viewable_room(&st.spaces, room).map(|(s, r)| (s.clone(), r.clone()))?;
                let (s1, r1) = (space.clone(), room.clone());
                items.push(item("open", "hash", t("shell_open_room"), None, false, false, Rc::new(move |this, _, cx| this.open_place(&s1, Some(&r1), OpenHow::Here, cx)), cx));
                let (s2, r2) = (space.clone(), room.clone());
                items.push(item("tab", "app-window", t("shell_open_in_new_tab"), None, false, false, Rc::new(move |this, _, cx| this.open_place(&s2, Some(&r2), OpenHow::Tab, cx)), cx));
                let (s3, r3) = (space.clone(), room.clone());
                items.push(item("beside", "columns-2", t("shell_open_beside"), None, false, false, Rc::new(move |this, _, cx| this.open_place(&s3, Some(&r3), OpenHow::Beside, cx)), cx));
                items.push(menu::menu_separator(cx));
                let rid = room.clone();
                items.push(item("copy-id", "copy", t("shell_room_copy_id"), None, false, false, Rc::new(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(rid.clone()))), cx));
                // Only text rooms hold messages to notify of; their default is their Space's level.
                if r.kind == ROOM_TEXT {
                    let inherited = st.notification_levels.get(&sp.id).copied().unwrap_or(sp.default_notifications.unwrap_or(1));
                    items.push(notifications(room.clone(), 1, Some(inherited), cx));
                }
            }
            // ChatMenuItems: a chat's row in the sidebar, or a recent chat of an empty pane, which names no keys (a click
            // there opens it in that pane) and opens from that pane.
            MenuOf::Conversation(id) | MenuOf::RecentChat { conversation: id, .. } => {
                let leaf = match &of {
                    MenuOf::RecentChat { leaf, .. } => Some(leaf.clone()),
                    _ => None,
                };
                let (tab_keys, beside_keys) = if leaf.is_some() { (None, None) } else { (Some(keys_tab.as_str()), Some(keys_beside.as_str())) };
                let (i1, l1) = (id.clone(), leaf.clone());
                items.push(item("tab", "app-window", t("shell_open_in_new_tab"), tab_keys, false, false, Rc::new(move |this, _, cx| this.open_conversation_from(&i1, l1.as_deref(), OpenHow::Tab, cx)), cx));
                let (i2, l2) = (id.clone(), leaf);
                items.push(item("beside", "columns-2", t("shell_open_beside"), beside_keys, false, false, Rc::new(move |this, _, cx| this.open_conversation_from(&i2, l2.as_deref(), OpenHow::Beside, cx)), cx));
                items.push(menu::menu_separator(cx));
                let pinned = self.pins.chats.contains(id);
                let i3 = id.clone();
                items.push(item("pin", if pinned { "pin-off" } else { "pin" }, if pinned { t("shell_unpin") } else { t("shell_pin_to_top") }, None, false, false, Rc::new(move |this, _, cx| this.toggle_chat_pin(&i3, cx)), cx));
                items.push(notifications(id.clone(), 2, None, cx));
            }
            // A pane's title: the pane's own actions, as its More has them (paneItems), then the room it shows, as its
            // Space has it, with its own items (roomMenu), or a group's Rename and Leave, as its More has them.
            MenuOf::PaneTitle(leaf_id) => {
                let Some(leaf) = crate::shell::pane::find_leaf(&self.root, leaf_id).cloned() else {
                    self.sidebar_menu = None;
                    return None;
                };
                let (h, v, c) = (leaf_id.clone(), leaf_id.clone(), leaf_id.clone());
                items.push(item("split-h", "columns-2", t("shell_split_horizontally"), None, false, false, Rc::new(move |this, _, cx| this.split_pane(&h, "h", cx)), cx));
                items.push(item("split-v", "rows-2", t("shell_split_vertically"), None, false, false, Rc::new(move |this, _, cx| this.split_pane(&v, "v", cx)), cx));
                if matches!(self.root, crate::shell::pane::PaneNode::Split { .. }) {
                    items.push(menu::menu_separator(cx));
                    items.push(item("close-pane", "x", t("shell_pane_close"), None, false, false, Rc::new(move |this, _, cx| this.close_pane(&c, cx)), cx));
                }
                let active = leaf.tabs.iter().find(|t| Some(&t.channel_id) == leaf.active_channel_id.as_ref());
                let room = active.filter(|t| !t.is_conversation()).and_then(|t| st.space(&t.space_id).and_then(|s| s.rooms.iter().find(|r| r.id == t.channel_id).map(|r| (s.clone(), r.clone()))));
                if let Some((sp, r)) = room {
                    let own = crate::chat::context_menus::room_menu(&sp, &r);
                    items.push(menu::menu_separator(cx));
                    let rid = r.id.clone();
                    items.push(item("copy-id", "copy", t("shell_room_copy_id"), None, false, false, Rc::new(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(rid.clone()))), cx));
                    if own.invite {
                        let (s1, r1, n1) = (sp.id.clone(), r.id.clone(), r.name.clone());
                        items.push(item("invite", "link", t("shell_invite_people"), None, false, false, Rc::new(move |this, _, cx| this.open_invite(&s1, &r1, &n1, cx)), cx));
                    }
                    // Its default is its Space's level.
                    if own.notifications {
                        let inherited = st.notification_levels.get(&sp.id).copied().unwrap_or(sp.default_notifications.unwrap_or(1));
                        items.push(notifications(r.id.clone(), 1, Some(inherited), cx));
                    }
                    if own.settings {
                        let (s2, r2) = (sp.id.clone(), r.id.clone());
                        items.push(item("settings", "settings", t("shell_room_settings"), None, false, false, Rc::new(move |this, _, cx| this.open_room_settings(&s2, &r2, cx)), cx));
                    }
                }
                let conv = active.filter(|t| t.is_conversation()).and_then(|t| st.conversations.iter().find(|c| c.id == t.channel_id).cloned());
                let group = conv.map(|c| self.group_menu_items(&c, cx)).unwrap_or_default();
                if !group.is_empty() {
                    items.push(menu::menu_separator(cx));
                    items.extend(group);
                }
            }
            // OpenChatMenuItems: the tab's menu as the strip has it, less what would do nothing there (openChatMenu): no
            // Split with without another tab, no Close other tabs, to the left or to the right without any, no key, and
            // no Hide tabs, as no strip shows the tabs.
            MenuOf::OpenChat(channel) => {
                let Some(leaf) = crate::shell::pane::find_leaf(&self.root, &self.focused).filter(|l| l.tabs.iter().any(|t| &t.channel_id == channel)).cloned() else {
                    self.sidebar_menu = None;
                    return None;
                };
                let tab_menu = crate::chat::context_menus::tab_menu(&leaf.tabs, channel, matches!(self.root, crate::shell::pane::PaneNode::Split { .. }));
                if tab_menu.separate {
                    items.push(item("separate", "", t("shell_separate_split"), None, false, false, Rc::new(|this, _, cx| this.separate_split(cx)), cx));
                } else if !tab_menu.split_with.is_empty() {
                    let panel: Vec<AnyElement> = tab_menu
                        .split_with
                        .iter()
                        .map(|other| {
                            let (keep, moved) = (channel.clone(), other.channel_id.clone());
                            let title = crate::shell::pane::tab_title(other, &st.conversations, st.me());
                            menu::menu_item(SharedString::from(format!("sbm-split-{}", other.channel_id)), None, title, None, false, false, cx.listener(move |this, _, _, cx| {
                                this.sidebar_menu = None;
                                this.split_tabs(&keep, &moved, cx);
                                cx.notify();
                            }), cx)
                        })
                        .collect();
                    items.push(menu::sub_trigger("sbm-split", Some("columns-2"), t("shell_split_with"), sub_open, panel, open_sub(), close_sub(), cx));
                }
                let c1 = channel.clone();
                items.push(item("split-chat", "", t("shell_split_with_chat"), None, false, false, Rc::new(move |this, window, cx| {
                    this.activate_tab(&c1, cx);
                    this.open_switcher(OpenHow::Beside, window, cx);
                }), cx));
                items.push(menu::menu_separator(cx));
                let close = |ids: Vec<String>| -> Rc<dyn Fn(&mut AppView, &mut Window, &mut Context<AppView>)> { Rc::new(move |this, _, cx| this.close_tabs(&ids, cx)) };
                items.push(item("close", "", t("shell_close_tab"), None, false, false, close(vec![channel.clone()]), cx));
                for (id, key, ids) in [("close-others", "shell_close_other_tabs", tab_menu.others), ("close-left", "shell_close_tabs_left", tab_menu.left), ("close-right", "shell_close_tabs_right", tab_menu.right)] {
                    if !ids.is_empty() {
                        items.push(item(id, "", t(key), None, false, false, close(ids), cx));
                    }
                }
                items.push(menu::menu_separator(cx));
                items.push(item("close-all", "", t("shell_close_all_tabs"), None, false, false, close(leaf.tabs.iter().map(|t| t.channel_id.clone()).collect()), cx));
            }
            // TabBar's menu: Separate split view in a split, else Split with the pane's other tabs; Split with a chat;
            // Close tab, then Close other tabs, those to the left and those to the right, each disabled where it would
            // close nothing; Close all tabs; Hide tabs. It closes once the focused pane no longer has the tab.
            MenuOf::StripTab(channel) => {
                let Some(leaf) = crate::shell::pane::find_leaf(&self.root, &self.focused).filter(|l| l.tabs.iter().any(|t| &t.channel_id == channel)).cloned() else {
                    self.sidebar_menu = None;
                    return None;
                };
                let tab_menu = crate::chat::context_menus::tab_menu(&leaf.tabs, channel, matches!(self.root, crate::shell::pane::PaneNode::Split { .. }));
                if tab_menu.separate {
                    items.push(item("separate", "", t("shell_separate_split"), None, false, false, Rc::new(|this, _, cx| this.separate_split(cx)), cx));
                } else {
                    let mut panel: Vec<AnyElement> = tab_menu
                        .split_with
                        .iter()
                        .map(|other| {
                            let (keep, moved) = (channel.clone(), other.channel_id.clone());
                            let title = crate::shell::pane::tab_title(other, &st.conversations, st.me());
                            menu::menu_item(SharedString::from(format!("sbm-split-{}", other.channel_id)), None, title, None, false, false, cx.listener(move |this, _, _, cx| {
                                this.sidebar_menu = None;
                                this.split_tabs(&keep, &moved, cx);
                                cx.notify();
                            }), cx)
                        })
                        .collect();
                    if panel.is_empty() {
                        panel.push(menu::menu_item("sbm-split-none", None, t("shell_no_other_tabs"), None, false, true, |_, _, _| {}, cx));
                    }
                    items.push(menu::sub_trigger("sbm-split", Some("columns-2"), t("shell_split_with"), sub_open, panel, open_sub(), close_sub(), cx));
                }
                let c1 = channel.clone();
                items.push(item("split-chat", "", t("shell_split_with_chat"), None, false, false, Rc::new(move |this, window, cx| {
                    this.activate_tab(&c1, cx);
                    this.open_switcher(OpenHow::Beside, window, cx);
                }), cx));
                items.push(menu::menu_separator(cx));
                let close = |ids: Vec<String>| -> Rc<dyn Fn(&mut AppView, &mut Window, &mut Context<AppView>)> { Rc::new(move |this, _, cx| this.close_tabs(&ids, cx)) };
                let close_keys = crate::shell::shell_keys(crate::shell::ShellKey::CloseTab);
                items.push(item("close", "", t("shell_close_tab"), Some(close_keys.as_str()), false, false, close(vec![channel.clone()]), cx));
                for (id, key, ids) in [("close-others", "shell_close_other_tabs", tab_menu.others), ("close-left", "shell_close_tabs_left", tab_menu.left), ("close-right", "shell_close_tabs_right", tab_menu.right)] {
                    let none = ids.is_empty();
                    items.push(item(id, "", t(key), None, false, none, close(ids), cx));
                }
                items.push(menu::menu_separator(cx));
                items.push(item("close-all", "", t("shell_close_all_tabs"), None, false, false, close(leaf.tabs.iter().map(|t| t.channel_id.clone()).collect()), cx));
                // Hide tabs, the strip and all (#777): the title line's Show tabs brings them back.
                items.push(menu::menu_separator(cx));
                let hide_keys = crate::shell::shell_keys(crate::shell::ShellKey::ToggleTabs);
                items.push(item("hide-tabs", "", t("shell_hide_tabs"), Some(hide_keys.as_str()), false, false, Rc::new(|this, _, cx| this.toggle_tabs(cx)), cx));
            }
            // StatusMenu's right-click: the statuses as a choice, the custom status, then Change display name, Copy user
            // ID and Settings, as the menu bar's Settings… opens them.
            MenuOf::Me => {
                let Some(user) = st.current_user.clone() else {
                    self.sidebar_menu = None;
                    return None;
                };
                let current = crate::shell::status_menu::chosen_status(user.status);
                for (status, label, note) in crate::shell::status_menu::STATUS_CHOICES {
                    let pick = cx.listener(move |this, _, _, cx| {
                        this.sidebar_menu = None;
                        this.choose_status(status, cx);
                        cx.notify();
                    });
                    items.push(crate::shell::status_menu::status_choice(SharedString::from(format!("sbm-status-{status}")), status, label, note, status == current, self.status_saving, pick, &th).w_full().into_any_element());
                }
                let set = user.status_text.is_some() || user.status_emoji.is_some();
                items.push(item("custom-status", "smile-plus", tv("status_custom_menu", &[("state", if set { "set" } else { "unset" }.into())]), None, false, false, Rc::new(|this, window, cx| this.open_custom_status(window, cx)), cx));
                items.push(menu::menu_separator(cx));
                items.push(item("display-name", "pencil", t("people_menu_display_name"), None, false, false, Rc::new(|this, window, cx| this.change_display_name(window, cx)), cx));
                let uid = user.id.clone();
                items.push(item("copy-user-id", "copy", t("people_menu_copy_id"), None, false, false, Rc::new(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(uid.clone()))), cx));
                items.push(menu::menu_separator(cx));
                items.push(item("me-settings", "settings", t("shell_settings"), None, false, false, Rc::new(|this, _, cx| this.open_settings(cx)), cx));
            }
        }
        let view = cx.entity().downgrade();
        Some(
            menu::menu_panel(at, items, move |_, cx| {
                let _ = view.update(cx, |this, cx| this.close_sidebar_menu(cx));
            }, cx)
            .into_any_element(),
        )
    }
}
