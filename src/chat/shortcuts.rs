//! Chat's window keys (Chat.svelte's handleGlobalKeyDown): Ctrl+↑ and Ctrl+↓ pick the message the box replies to, and
//! with Shift one of the user's own messages to edit. They're the keys of the chat the focus is in, else the focused
//! pane's (takesChatShortcut), never a dialog's or a menu's. A character typed while no field has the focus goes into
//! the focused pane's message box.
use std::collections::HashSet;

use gpui::{App, Context, Keystroke, Window};

use crate::chat::actions::editable;
use crate::chat::model::GatewayMessage;
use crate::shell::AppView;
use crate::store::store;

/// One of Chat's Ctrl+arrows: Ctrl on every system, macOS's ⌃ too, as the source reads `event.ctrlKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    /// With Shift: one of the user's own messages to edit; without, the message to reply to.
    pub edit: bool,
    /// ↑ goes to an older message, ↓ to a newer one.
    pub older: bool,
}

pub(crate) fn step_key(k: &Keystroke) -> Option<Step> {
    let older = match k.key.as_str() {
        "up" => true,
        "down" => false,
        _ => return None,
    };
    k.modifiers.control.then_some(Step { edit: k.modifiers.shift, older })
}

/// The character a key types, which the source reads as `event.key` of one character (one UTF-16 unit), with neither
/// Ctrl, Alt nor ⌘ held: a letter, a digit, a mark, a space; none for a named key.
pub(crate) fn typed_char(k: &Keystroke) -> Option<String> {
    let m = &k.modifiers;
    if m.control || m.alt || m.platform {
        return None;
    }
    // Windows names Space without the character it types.
    let typed = k.key_char.as_deref().or((k.key == "space").then_some(" "))?;
    let mut chars = typed.chars();
    let c = chars.next()?;
    (chars.next().is_none() && c.len_utf16() == 1 && !c.is_control()).then(|| typed.to_string())
}

/// A dead key, the source's `event.key` of "Dead", with neither Ctrl, Alt nor ⌘ held: one that types nothing by itself,
/// which the system makes one character of with the next key («´» then «e» is «é»). GPUI's Windows platform gives it
/// an empty `key_char` (vendor/gpui.patch); Linux's composes it itself, giving the next key the character made.
pub(crate) fn dead_key(k: &Keystroke) -> bool {
    let m = &k.modifiers;
    !(m.control || m.alt || m.platform) && k.key_char.as_deref() == Some("")
}

/// stepFrom (lib/keyboard.ts): where a step goes on from, its message's place in the list now, wherever the messages
/// that came since moved it (#656), else the place it was at; none before the first step.
pub(crate) fn step_from(step: Option<usize>, ids: &[&str], id: Option<&str>) -> Option<usize> {
    let step = step?;
    Some(id.and_then(|id| ids.iter().position(|m| *m == id)).unwrap_or(step))
}

/// Where a step goes from where it is: ↑ to the next older message, the newest before any step; ↓ to the next newer
/// one, or past the newest back to none (the reply dropped, the edit closed); ↓ before any step does nothing.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Go {
    To(usize),
    Back,
    Stay,
}

pub(crate) fn go(at: Option<usize>, older: bool) -> Go {
    match (at, older) {
        (None, true) => Go::To(0),
        (Some(at), true) => Go::To(at + 1),
        (None, false) => Go::Stay,
        (Some(0), false) => Go::Back,
        (Some(at), false) => Go::To(at - 1),
    }
}

/// getAllMessages: what Ctrl+↑ replies to, newest first. An ephemeral message isn't the room's, so nothing replies to
/// it, and a notice's row has no Reply. The list is in the order its messages came, so newest first is it reversed, as
/// the source sorts by their dates: a send still going is the newest, as its date is when it went.
pub(crate) fn reply_targets<'a>(shown: impl DoubleEndedIterator<Item = &'a GatewayMessage>) -> Vec<&'a GatewayMessage> {
    shown.rev().filter(|m| !m.is_ephemeral() && !m.is_notice()).collect()
}

/// getOwnMessages: what Ctrl+Shift+↑ and ↑ in the empty box edit, newest first: the user's own messages with text,
/// which a notice of theirs (a pin's, a call's they placed) isn't, nor a send that failed.
pub(crate) fn own_messages<'a>(shown: impl DoubleEndedIterator<Item = &'a GatewayMessage>, me: &str, failed: &HashSet<String>) -> Vec<&'a GatewayMessage> {
    shown.rev().filter(|m| m.author_id.as_deref() == Some(me) && editable(m, true) && !m.is_notice() && !failed.contains(m.nonce.as_deref().unwrap_or_default())).collect()
}

impl AppView {
    /// The chat of the focused pane (Chat's `paneFocused`), while the pane shows it as one: a text room's or a
    /// conversation's, none under the Friends view, which hides the panes, in a voice room or an empty pane, or for a
    /// conversation this platform shows no chat of (leaf_content's choice).
    pub(crate) fn focused_chat(&self, cx: &App) -> Option<String> {
        let tab = self.active_tab().filter(|_| !self.show_friends)?;
        let st = &store(cx).read(cx).state;
        let chat = if tab.is_conversation() {
            crate::chat::conversation::chats_here() && st.conversations.iter().any(|c| c.id == tab.channel_id)
        } else {
            st.space(&tab.space_id).is_some_and(|s| s.rooms.iter().any(|r| r.id == tab.channel_id && r.kind == crate::model::ROOM_TEXT))
        };
        (chat && self.room_views.contains_key(&tab.channel_id)).then(|| tab.channel_id.clone())
    }

    /// handleGlobalKeyDown for a key no chat took, the focus in none: Ctrl+arrows are the focused pane's chat's, and a
    /// character typed while no field has the focus goes into its box (focusAndInsert): at the end of its text, the box
    /// taking the focus, its caret after it. A dead key types nothing there: the box takes the focus for the character
    /// the system makes of it with the next key (#323). Keys pressed in a dialog or a menu are theirs.
    pub(crate) fn window_chat_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_or_menu_open(cx) {
            return;
        }
        let Some(chat) = self.focused_chat(cx) else { return };
        if let Some(step) = step_key(&ev.keystroke) {
            cx.stop_propagation();
            self.chat_step(&chat, step, window, cx);
            return;
        }
        // isOtherInputActive: a field keeps what's typed in it, the platform's text input putting it there.
        if window.context_stack().iter().any(|c| c.contains("TextInput") || c.contains("MessageBox")) {
            return;
        }
        let typed = typed_char(&ev.keystroke);
        if typed.is_none() && !dead_key(&ev.keystroke) {
            return;
        }
        // A command's row has no message box, nor a recording's, which takes its place.
        let Some(input) = self.room_views.get(&chat).filter(|v| v.command.is_none() && !self.recordings.contains_key(&chat)).map(|v| v.input.clone()) else { return };
        if let Some(typed) = typed {
            // focusAndInsert writes the character without looking for suggestions: an @, a # or a / opens none until
            // the box's next key.
            if let Some(v) = self.room_views.get_mut(&chat) {
                v.quiet_change = true;
            }
            cx.stop_propagation();
            input.update(cx, |b, cx| b.insert_at_end(&typed, cx));
        } else {
            // A dead key goes on to the system (Windows' TranslateMessage), which holds it for the next key: the
            // character it makes of the two comes through the platform's text input, as a key typed in the box does.
            // So the box takes the focus now, its caret at the end, where focusAndInsert writes that character.
            input.update(cx, |b, cx| b.caret_to_end(cx));
        }
        window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx));
    }

    /// One of Chat's Ctrl+arrows in the chat `room` (its box's key), which steps on from its message (#656): to an older
    /// or a newer one, or back to none. A step past the oldest loaded does nothing.
    pub(crate) fn chat_step(&mut self, room: &str, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        if step.edit {
            let own = self.own_messages_in(room, cx);
            let ids: Vec<&str> = own.iter().map(|m| m.id.as_str()).collect();
            let editing = self.editing.get(room).map(|e| e.id.clone());
            // editMessageIndex is none while nothing is edited here.
            let at = self.room_views.get(room).and_then(|v| v.edit_step).filter(|_| editing.is_some());
            match go(step_from(at, &ids, editing.as_deref()), step.older) {
                Go::To(i) => self.edit_at(room, &own, i, window, cx),
                // editMessage(null): an edit whose save waits stays, and its step with it (#326).
                Go::Back => {
                    if self.close_edit(room, cx) {
                        if let Some(v) = self.room_views.get_mut(room) {
                            v.edit_step = None;
                        }
                    }
                    cx.notify();
                }
                Go::Stay => {}
            }
            return;
        }
        let targets: Vec<String> = self.list_of(room).map(|l| reply_targets(l.shown()).into_iter().map(|m| m.id.clone()).collect()).unwrap_or_default();
        let Some(v) = self.room_views.get_mut(room) else { return };
        let ids: Vec<&str> = targets.iter().map(String::as_str).collect();
        let replying = v.reply.as_ref().map(|(id, _)| id.clone());
        // replyMessageIndex is none while the box replies to nothing.
        let at = v.reply_step.filter(|_| replying.is_some());
        match go(step_from(at, &ids, replying.as_deref()), step.older) {
            // tryReplyAtIndex's setReply: the reply's @ on, the focus where it is.
            Go::To(i) => {
                if let Some(id) = targets.get(i) {
                    v.reply = Some((id.clone(), true));
                    v.reply_step = Some(i);
                    cx.notify();
                }
            }
            Go::Back => {
                v.reply = None;
                v.reply_step = None;
                cx.notify();
            }
            Go::Stay => {}
        }
    }

    /// tryEditLastMessage: ↑ in the empty box edits the newest of the user's own messages there. A list that doesn't
    /// reach the present (a jump's pages, or its window cut below its reader, #865) goes there first, as the jump to the
    /// newest message takes it, and the edit opens once its newest page is in.
    pub(crate) fn edit_last(&mut self, room: &str, window: &mut Window, cx: &mut Context<Self>) {
        if store(cx).read(cx).state.room_messages.get(room).is_some_and(|l| l.has_more_below) {
            if let Some(l) = self.list_of(room) {
                l.edit_once_present();
            }
            store(cx).update(cx, |s, cx| s.to_present(room, cx));
            return;
        }
        let own = self.own_messages_in(room, cx);
        self.edit_at(room, &own, 0, window, cx);
    }

    /// tryEditAtIndex: the edit of the `index`-th of the user's own messages here, newest first, unless it's the one
    /// edited already. Its box takes the focus, which brings its row into view (InlineMessageEditor's focus()). None
    /// while the open edit's save waits, whose step stays (#326).
    fn edit_at(&mut self, room: &str, own: &[GatewayMessage], index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = own.get(index) else { return };
        if !self.edit_gives_way(room, Some(m.id.as_str())) {
            return;
        }
        if self.editing.get(room).is_none_or(|e| e.id != m.id) {
            self.start_edit(room, m, window, cx);
            if let Some(l) = self.list_of(room) {
                l.reveal_edit = Some(m.id.clone());
            }
        }
        if let Some(v) = self.room_views.get_mut(room) {
            v.edit_step = Some(index);
        }
        cx.notify();
    }

    /// The user's own messages to edit in the chat, newest first, as its list drew them (a conversation's with the text
    /// this device holds).
    fn own_messages_in(&mut self, room: &str, cx: &App) -> Vec<GatewayMessage> {
        let s = store(cx).read(cx);
        let (Some(me), Some(l)) = (s.state.me(), self.list_of(room)) else { return vec![] };
        own_messages(l.shown(), me, &s.failed_nonces).into_iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::model::{flags, kind};

    fn message(id: &str, author: &str, content: &str) -> GatewayMessage {
        GatewayMessage { id: id.into(), author_id: Some(author.into()), content: Some(content.into()), ..Default::default() }
    }

    fn ids(list: Vec<&GatewayMessage>) -> Vec<&str> {
        list.into_iter().map(|m| m.id.as_str()).collect()
    }

    // Chat's Ctrl+↑ and Ctrl+↓ pick the message to reply to, with Shift one of the user's own to edit (#309): Ctrl on
    // every system, whatever else is held but Shift, and the arrows alone.
    #[test]
    fn ctrl_and_the_arrows_are_the_steps() {
        let key = |k: &str| step_key(&Keystroke::parse(k).expect("a keystroke"));
        assert_eq!(key("ctrl-up"), Some(Step { edit: false, older: true }));
        assert_eq!(key("ctrl-down"), Some(Step { edit: false, older: false }));
        assert_eq!(key("ctrl-shift-up"), Some(Step { edit: true, older: true }));
        assert_eq!(key("ctrl-shift-down"), Some(Step { edit: true, older: false }));
        assert_eq!(key("ctrl-alt-up"), Some(Step { edit: false, older: true }));
        for k in ["up", "shift-up", "alt-up", "cmd-up", "cmd-shift-down", "ctrl-left", "ctrl-k"] {
            assert_eq!(key(k), None, "{k}");
        }
    }

    // stepFrom and the handler's branches: each step goes on from its message wherever it moved (#656), ↑ from none to
    // the newest, ↓ from the newest back to none, and ↓ before any step stays.
    #[test]
    fn a_step_goes_on_from_its_message() {
        let list = ["d", "c", "b", "a"];
        assert_eq!(step_from(None, &list, Some("b")), None);
        assert_eq!(step_from(Some(1), &list, Some("b")), Some(2));
        assert_eq!(step_from(Some(1), &list, Some("gone")), Some(1));
        assert_eq!(step_from(Some(3), &list, None), Some(3));
        assert_eq!(go(None, true), Go::To(0));
        assert_eq!(go(Some(2), true), Go::To(3));
        assert_eq!(go(None, false), Go::Stay);
        assert_eq!(go(Some(0), false), Go::Back);
        assert_eq!(go(Some(2), false), Go::To(1));
    }

    // getAllMessages: anything but an ephemeral message or a notice, newest first, a send still going included.
    #[test]
    fn a_reply_goes_to_any_message_but_an_ephemeral_one_or_a_notice() {
        let mut ephemeral = message("m2", "bot", "only you");
        ephemeral.flags = Some(flags::EPHEMERAL);
        let mut pin = message("m3", "me", "");
        pin.kind = kind::PIN_NOTICE;
        let mut going = message("n5", "me", "on its way");
        going.nonce = Some("n5".into());
        let list = [message("m1", "me", "mine"), ephemeral, pin, message("m4", "ana", "hers"), going];
        assert_eq!(ids(reply_targets(list.iter())), ["n5", "m4", "m1"]);
    }

    // getOwnMessages: the user's own with text, which isn't a voice note, a sticker, components, a deferred answer, a
    // notice or a send that failed, newest first; a send still going is one.
    #[test]
    fn an_edit_goes_to_the_users_own_messages_with_text() {
        let mine = |id: &str, f: &dyn Fn(&mut GatewayMessage)| {
            let mut m = message(id, "me", "text");
            f(&mut m);
            m
        };
        let list = [
            mine("m1", &|_| {}),
            message("m2", "ana", "hers"),
            mine("m3", &|m| m.content = Some("  \n ".into())),
            mine("m4", &|m| m.kind = kind::VOICE),
            mine("m5", &|m| m.sticker_attachment_id = Some("s".into())),
            mine("m6", &|m| m.default_sticker_id = Some("ghost/wave".into())),
            mine("m7", &|m| m.flags = Some(flags::IS_COMPONENTS_V2)),
            mine("m8", &|m| m.flags = Some(flags::LOADING)),
            mine("m9", &|m| m.kind = kind::CALL),
            mine("n10", &|m| m.nonce = Some("n10".into())),
            mine("n11", &|m| m.nonce = Some("n11".into())),
            // A webhook's message is its author's by the webhook's ID alone.
            mine("m12", &|m| {
                m.author_id = None;
                m.webhook_id = Some("me".into());
            }),
        ];
        let failed: HashSet<String> = ["n11".to_string()].into();
        assert_eq!(ids(own_messages(list.iter(), "me", &failed)), ["n10", "m1"]);
        assert!(own_messages(list.iter(), "nobody", &failed).is_empty());
    }

    // The keys that type (#310): a character with neither Ctrl, Alt nor ⌘, Shift's capitals and accents included, and
    // Space, which Windows names without its character; not a named key, a control character, or one past the BMP,
    // which the source's `key.length` counts as two.
    #[test]
    fn a_typed_character_is_one_without_ctrl_alt_or_cmd() {
        let typed = |keys: &str, ch: Option<&str>| {
            let mut k = Keystroke::parse(keys).expect("a keystroke");
            k.key_char = ch.map(str::to_string);
            typed_char(&k)
        };
        assert_eq!(typed("a", Some("a")).as_deref(), Some("a"));
        assert_eq!(typed("shift-a", Some("A")).as_deref(), Some("A"));
        assert_eq!(typed("2", Some("@")).as_deref(), Some("@"));
        assert_eq!(typed("e", Some("é")).as_deref(), Some("é"));
        assert_eq!(typed("space", Some(" ")).as_deref(), Some(" "));
        assert_eq!(typed("space", None).as_deref(), Some(" "));
        for (keys, ch) in [("ctrl-a", None), ("alt-a", Some("å")), ("cmd-a", Some("a")), ("ctrl-shift-space", None), ("enter", Some("\n")), ("tab", Some("\t")), ("escape", None), ("backspace", None), ("up", None), ("f2", None)] {
            assert_eq!(typed(keys, ch), None, "{keys}");
        }
        assert_eq!(typed("x", Some("😀")), None);
        assert_eq!(typed("x", Some("ab")), None);
    }

    // A dead key (#323): an empty key_char, which GPUI's Windows platform gives one (vendor/gpui.patch), with neither
    // Ctrl, Alt nor ⌘. It types nothing: outside the fields the box takes the focus, its caret at the end, and the key
    // isn't stopped, so the system holds it and the character it makes of it with the next key comes through the box's
    // own text input.
    #[test]
    fn a_dead_key_types_nothing_and_goes_on_to_the_system() {
        let key = |keys: &str, ch: Option<&str>| {
            let mut k = Keystroke::parse(keys).expect("a keystroke");
            k.key_char = ch.map(str::to_string);
            k
        };
        for keys in ["´", "¨", "`", "^"] {
            let k = key(keys, Some(""));
            assert!(dead_key(&k), "{keys}");
            assert_eq!(typed_char(&k), None, "{keys}");
        }
        for (keys, ch) in [("alt-´", Some("")), ("ctrl-alt-´", Some("")), ("cmd-´", Some("")), ("´", Some("´")), ("e", Some("é")), ("´", None), ("up", None), ("space", None)] {
            assert!(!dead_key(&key(keys, ch)), "{keys}");
        }
        let src = |s: &str| s.replace("\r\n", "\n");
        let own = src(include_str!("shortcuts.rs"));
        let window_key = &own[own.find("pub(crate) fn window_chat_key(").unwrap()..];
        let window_key = &window_key[..window_key.find("\n    }\n").unwrap()];
        assert!(window_key.contains("if typed.is_none() && !dead_key(&ev.keystroke) {\n            return;\n        }"));
        let dead = &window_key[window_key.find("} else {").unwrap()..];
        assert!(dead.contains("input.update(cx, |b, cx| b.caret_to_end(cx));"));
        assert!(!dead.contains("stop_propagation") && !dead.contains("insert_at_end") && !dead.contains("quiet_change"));
        assert!(dead.contains("window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx));"));
        let patch = src(include_str!("../../vendor/gpui/src/platform/windows/events.rs"));
        assert!(patch.contains("key_char = if dead { Some(String::new()) } else { typed };"));
    }

    // Where a typed key goes (#310): only with no dialog or menu open, no field focused, and the focused pane showing a
    // chat; then into that chat's box, which takes the focus, but for a command's row or a recording, which have none.
    // The fields are the two kinds of box the app has.
    #[test]
    fn a_key_typed_outside_the_fields_goes_into_the_focused_panes_box() {
        let src = |s: &str| s.replace("\r\n", "\n");
        let own = src(include_str!("shortcuts.rs"));
        let key = &own[own.find("pub(crate) fn window_chat_key(").unwrap()..];
        let key = &key[..key.find("\n    }\n").unwrap()];
        let at = |part: &str| key.find(part).unwrap_or_else(|| panic!("{part}"));
        assert!(at("self.dialog_or_menu_open(cx)") < at("self.focused_chat(cx)"));
        assert!(at("self.chat_step(&chat, step, window, cx);\n            return;") < at("window.context_stack().iter().any(|c| c.contains(\"TextInput\") || c.contains(\"MessageBox\"))"));
        assert!(at("c.contains(\"MessageBox\")") < at("typed_char(&ev.keystroke)"));
        assert!(key.contains(".filter(|v| v.command.is_none() && !self.recordings.contains_key(&chat))"));
        assert!(at("cx.stop_propagation();\n            input.update(cx, |b, cx| b.insert_at_end(&typed, cx));") < at("window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx));"));
        assert!(src(include_str!("../ui/text_input.rs")).contains(".key_context(\"TextInput\")"));
        assert!(src(include_str!("../ui/message_box.rs")).contains(".key_context(if self.edits.is_some() { \"MessageBox EditBox\" } else { \"MessageBox\" })"));
    }

    // Where the keys go (#309): the chat with the focus takes them, its box, its edit and its messages, unless a dialog
    // or a menu is open; with the focus in no chat, the focused pane's chat, which the window hands them to; ↑ in the
    // empty box edits through the same list; and a box that goes leaves the focus to the window, whose keys then reach
    // the chats, as the page's body does.
    #[test]
    fn the_keys_go_to_the_chat_with_the_focus_else_the_focused_panes() {
        let src = |s: &str| s.replace("\r\n", "\n");
        let view = src(include_str!("view.rs"));
        let chat = &view[view.find("pub(crate) fn room_chat(").unwrap()..];
        let chat = &chat[..chat.find("\n    }\n").unwrap()];
        assert!(chat.contains(
            "if let Some(step) = crate::chat::shortcuts::step_key(&ev.keystroke) {\n                    if !this.dialog_or_menu_open(cx) {\n                        cx.stop_propagation();\n                        this.chat_step(&key_room, step, window, cx);"
        ), "{chat}");
        assert!(view.contains("MessageBoxEvent::EditLast if in_thread => {}\n                MessageBoxEvent::EditLast => this.edit_last(&room_id, window, cx),"));
        let shell = src(include_str!("../shell/mod.rs"));
        assert!(shell.contains(".on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| this.window_chat_key(ev, window, cx)))"));
        assert!(shell.contains("cx.on_focus_lost(window, |this, window, cx| {\n            if !crate::ui::focus::lost(&this.focus, window, cx) {\n                this.focus.focus(window);\n            }\n        })\n        .detach();"));
        let own = src(include_str!("shortcuts.rs"));
        let window_key = &own[own.find("pub(crate) fn window_chat_key(").unwrap()..];
        assert!(window_key.find("self.dialog_or_menu_open(cx)").unwrap() < window_key.find("self.focused_chat(cx)").unwrap());
    }

    // focusAndInsert skips checkAutocomplete: an @, a # or a / typed outside the box opens no suggestions, and the box's
    // next key looks for them, as any typing does.
    #[test]
    fn a_key_typed_outside_the_box_opens_no_suggestions() {
        let src = |s: &str| s.replace("\r\n", "\n");
        let own = src(include_str!("shortcuts.rs"));
        let key = &own[own.find("pub(crate) fn window_chat_key(").unwrap()..];
        let key = &key[..key.find("\n    }\n").unwrap()];
        assert!(key.find("v.quiet_change = true;").unwrap() < key.find("b.insert_at_end(&typed, cx)").unwrap());
        let view = src(include_str!("view.rs"));
        let changed = &view[view.find("MessageBoxEvent::Changed => {").unwrap()..];
        let changed = &changed[..changed.find("MessageBoxEvent::Submitted").unwrap()];
        assert!(changed.contains("if !this.room_views.get_mut(&key_id).is_some_and(|v| std::mem::take(&mut v.quiet_change)) {\n                        this.refresh_suggestion(&key_id, cx);"));
        assert_eq!(changed.matches("this.refresh_suggestion(").count(), 1);
    }
}
