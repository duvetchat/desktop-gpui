//! ForwardDialog (#375), one for the app: the chats to forward a message to, the latest first, searched by name, several
//! at once, and a note that goes after it. Once sent, each chat's row says how it went: one that failed says why, and Try
//! again sends only what's missing.
use std::sync::{Arc, Mutex};

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder, px, relative,
};

use crate::chat::forward::{self, Delivery, ForwardRequest, Place, Refused, Status, Stop, Target};
use crate::chat::forward_send::{self, Sender};
use crate::chat::model::GatewayMessage;
use crate::i18n::{t, tv};
use crate::shell::AppView;
use crate::store::store;
use crate::theme::{Theme, faces, mix_alpha, radius, theme};
use crate::ui::focus::{FocusStop, Stops};
use crate::ui::message_box::{MessageBox, MessageBoxEvent};
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::toast::Kind;
use crate::ui::{self, LitHover, Size, Variant};

/// The API's most characters in a message.
const NOTE_MAX: usize = 5000;

pub struct Forwarding {
    request: ForwardRequest,
    /// As they were when it opened, so that no row moves under the pointer as messages come.
    targets: Vec<Target>,
    picked: Vec<Target>,
    search: Entity<TextInput>,
    note: Entity<MessageBox>,
    /// The forwards on their way, or how they went; none while the chats are picked.
    deliveries: Arc<Mutex<Vec<Delivery>>>,
    sender: Option<Arc<Sender>>,
    /// What Cancel stops, while they're on their way.
    sending: Option<Stop>,
    /// Where its Cancel button was last drawn, which takes the focus as they start.
    dismiss: Stops,
}

impl Forwarding {
    fn deliveries(&self) -> Vec<Delivery> {
        self.deliveries.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn picked(&self, id: &str) -> bool {
        self.picked.iter().any(|t| t.id == id)
    }
}

impl AppView {
    /// forwardRequest: opens the dialog for a message, as its list shows it, the search in it focused.
    pub(crate) fn open_forward(&mut self, room: &str, space: &str, m: &GatewayMessage, cx: &mut Context<Self>) {
        self.message_menu = None;
        let request = ForwardRequest { message: m.clone(), space: space.to_string(), channel: room.to_string() };
        let st = &store(cx).read(cx).state;
        let targets = forward::forward_targets(&request, &st.spaces, &st.conversations, st.me(), |id| st.newest_known.get(id).cloned());
        let search = cx.new(|cx| TextInput::new(cx, t("chat_forward_search")));
        cx.subscribe(&search, |this, _, ev: &InputEvent, cx| {
            // The best match, as the quick switcher's Enter takes it.
            if let (InputEvent::Submitted, Some(f)) = (ev, &this.forwarding) {
                let query = f.search.read(cx).text().to_string();
                if let Some(first) = forward::search_targets(&f.targets, &query).into_iter().next().filter(|_| !query.trim().is_empty()) {
                    this.toggle_forward(first, cx);
                }
            }
            cx.notify();
        })
        .detach();
        let note = cx.new(|cx| {
            let mut b = MessageBox::new(cx, t("chat_forward_note_placeholder"));
            b.area = true;
            b
        });
        cx.subscribe(&note, |this, note, ev: &MessageBoxEvent, cx| match ev {
            MessageBoxEvent::Submitted => this.start_forward(cx),
            MessageBoxEvent::Escape => this.dismiss_forward(cx),
            _ => {
                // The textarea's maxlength: what's typed past it doesn't go in.
                let cut: Option<String> = Some(note.read(cx).text()).filter(|text| text.chars().count() > NOTE_MAX).map(|text| text.chars().take(NOTE_MAX).collect());
                if let Some(cut) = cut {
                    note.update(cx, |b, cx| b.set_text(cut, cx));
                }
                cx.notify();
            }
        })
        .detach();
        self.focus_when_drawn(&search, cx);
        self.forwarding = Some(Forwarding { request, targets, picked: vec![], search, note, deliveries: Arc::default(), sender: None, sending: None, dismiss: Stops::default() });
        cx.notify();
    }

    /// A chat picked, or no longer.
    fn toggle_forward(&mut self, target: Target, cx: &mut Context<Self>) {
        let Some(f) = self.forwarding.as_mut() else { return };
        match f.picked.iter().position(|t| t.id == target.id) {
            Some(at) => drop(f.picked.remove(at)),
            None => f.picked.push(target),
        }
        cx.notify();
    }

    fn start_forward(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.forwarding.as_mut().filter(|f| f.sender.is_none() && !f.picked.is_empty()) else { return };
        let (ask, asks) = smol::channel::unbounded::<forward_send::Ask>();
        let (went, late) = smol::channel::unbounded::<String>();
        f.sender = Some(Arc::new(Sender::new(&f.request, f.note.read(cx).text(), ask, went)));
        *f.deliveries.lock().unwrap_or_else(|e| e.into_inner()) = f.picked.iter().cloned().map(forward::delivery_to).collect();
        // The question about a verified contact's changed key, which the sending threads ask here and wait for.
        cx.spawn(async move |this, cx| {
            while let Ok((conversation, answer)) = asks.recv().await {
                let _ = this.update(cx, |this, cx| {
                    let no = answer.clone();
                    let go = Box::new(move |_: &mut AppView, _: &mut Context<AppView>| {
                        let _ = answer.try_send(true);
                    });
                    let no = Box::new(move |_: &mut AppView, _: &mut Context<AppView>| {
                        let _ = no.try_send(false);
                    });
                    this.ask_before_send(&conversation, go, Some(no), cx);
                });
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(nonce) = late.recv().await {
                let _ = this.update(cx, |this, cx| this.forward_went_late(&nonce, cx));
            }
        })
        .detach();
        self.send_forwards(cx);
    }

    /// A message that went once its Cancel had been answered: its row says so, or, with the dialog closed, a notice does.
    fn forward_went_late(&mut self, nonce: &str, cx: &mut Context<Self>) {
        let Some(f) = self.forwarding.as_ref().filter(|f| f.deliveries().iter().any(|d| d.nonce == nonce || d.note_nonce == nonce)) else {
            return self.toast(t("chat_upload_sent_before_cancel"), Kind::Info, cx);
        };
        // A retry on its way finds out by itself: its nonce posts nothing twice.
        if f.sending.is_none() {
            let note = f.sender.as_ref().is_some_and(|s| forward::ForwardSender::has_note(&**s));
            if let Some(d) = f.deliveries.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|d| d.nonce == nonce || d.note_nonce == nonce) {
                forward::went_late(d, nonce, note);
            }
            self.forwards_ended(cx);
        }
    }

    /// Every chat it hasn't gone to yet: all of them at first, then those that failed.
    fn send_forwards(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.forwarding.as_mut().filter(|f| f.sending.is_none()) else { return };
        let Some(sender) = f.sender.clone() else { return };
        // As it is as it goes, not as it was when the dialog opened.
        sender.sees(forward::as_it_is(&f.request, &store(cx).read(cx).state));
        let stop = Stop::default();
        f.sending = Some(stop.clone());
        // The button that was pressed goes: the one beside it stays, and stops them.
        self.focus_soon = f.dismiss.borrow().first().map(|(_, cancel)| cancel.clone());
        let deliveries = f.deliveries.clone();
        let (changed, changes) = smol::channel::unbounded::<()>();
        cx.background_spawn(async move {
            forward::deliver_all(&deliveries, &*sender, &stop, &|| {
                let _ = changed.try_send(());
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                let _ = this.update(cx, |_, cx| cx.notify());
            }
            let _ = this.update(cx, |this, cx| this.forwards_ended(cx));
        })
        .detach();
        cx.notify();
    }

    fn forwards_ended(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.forwarding.as_mut() else { return };
        let stopped = f.sending.take().is_some_and(|stop| stop.stopped());
        let deliveries = f.deliveries();
        let all_sent = deliveries.iter().all(|d| d.status == Status::Sent);
        if all_sent {
            self.toast(t("chat_forward_done"), Kind::Success, cx);
        }
        // One that went nowhere, stopped by the user, has nothing to say.
        if all_sent || (stopped && !deliveries.iter().any(|d| d.forwarded)) {
            self.close_forward(cx);
        }
        cx.notify();
    }

    /// Cancel, the sheet's × and Esc: they stop what's on its way, or close it. Neither waits for anything.
    fn dismiss_forward(&mut self, cx: &mut Context<Self>) {
        match self.forwarding.as_ref().and_then(|f| f.sending.as_ref()) {
            Some(stop) => stop.stop(),
            None => self.close_forward(cx),
        }
    }

    /// It closes, but not while they're on their way: each one's row says how it went.
    fn close_forward(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.forwarding.take_if(|f| f.sending.is_none()) else { return };
        cx.notify();
        // What didn't reach a conversation isn't sent later, on its own.
        let deliveries = f.deliveries();
        if deliveries.iter().all(|d| d.status == Status::Sent) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let went = cx.background_spawn(async move { forward_send::let_go_of_forwards(&deliveries) }).await;
            if went > 0 {
                let _ = this.update(cx, |this, cx| this.toast(t("chat_upload_sent_before_cancel"), Kind::Info, cx));
            }
        })
        .detach();
    }

    pub(crate) fn forward_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.forwarding.as_ref()?;
        let th = theme(cx).clone();
        let deliveries = f.deliveries();
        let sending = f.sending.is_some();
        let failed = deliveries.iter().filter(|d| d.status == Status::Failed).count();
        let me = store(cx).read(cx).state.me().map(str::to_string);
        let body = if deliveries.is_empty() {
            vec![self.forward_places(f, me.as_deref(), &th, window, cx), forward_note(f, &th, window, cx)]
        } else {
            let mut body = vec![forward_rows(&deliveries, me.as_deref(), &th)];
            if !sending && failed > 0 {
                // ERROR_NOTE.
                let note = div().px(px(12.)).py(px(8.)).rounded(px(11.)).bg(mix_alpha(th.c.danger, 0.1)).text_size(px(13.)).line_height(relative(1.35)).text_color(th.c.danger);
                body.push(note.child(tv("chat_forward_failed", &[("count", failed.into())])).into_any_element());
            }
            body
        };
        f.dismiss.borrow_mut().clear();
        let dismiss = ui::button("forward-dismiss", t(if !deliveries.is_empty() && !sending { "shell_close" } else { "dialog_cancel" }), Variant::Quiet, Size::Md, false, cx)
            .listed(&f.dismiss, 0)
            .on_click(cx.listener(|this, _, _, cx| this.dismiss_forward(cx)));
        let go = if deliveries.is_empty() {
            ui::button("forward-go", t("chat_forward"), Variant::Primary, Size::Md, f.picked.is_empty(), cx).when(!f.picked.is_empty(), |d| d.on_click(cx.listener(|this, _, _, cx| this.start_forward(cx))))
        } else if sending {
            ui::button("forward-go", "", Variant::Primary, Size::Md, true, cx).child(ui::button_spinner(th.c.on_accent)).child(t("chat_forward_sending"))
        } else {
            ui::button("forward-again", t("dialog_try_again"), Variant::Primary, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| this.send_forwards(cx)))
        };
        let close_outside = !sending && deliveries.is_empty() && f.note.read(cx).text().trim().is_empty();
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: t("chat_forward_title").into(),
                    description: None,
                    body,
                    foot: vec![div().flex_1().into_any_element(), dismiss.into_any_element(), go.min_w(px(80.)).into_any_element()],
                    width: 440.,
                    lead: None,
                    close_outside,
                },
                move |_, cx| drop(view.update(cx, |this, cx| this.dismiss_forward(cx))),
                window,
                cx,
            )
            .into_any_element(),
        )
    }

    /// The chats to pick from: the search, those picked, and the list, whose arrows move along the chats.
    fn forward_places(&self, f: &Forwarding, me: Option<&str>, th: &Theme, window: &Window, cx: &Context<Self>) -> AnyElement {
        let query = f.search.read(cx).text().trim().to_string();
        let shown = forward::search_targets(&f.targets, &query);
        let stops = Stops::default();
        let search_handle = f.search.read(cx).focus_handle(cx);
        let label = div().flex().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(t("chat_forward_to")).when(!f.picked.is_empty(), |d| {
            d.child(div().ml(px(4.)).text_color(th.c.accent_text).child(tv("people_new_chat_chosen", &[("count", f.picked.len().into())])))
        });
        // The search's ↓: the first chat takes the focus.
        let options = stops.clone();
        let search = div().flex_none().child(ui::field(&f.search, false, false, None, window, cx)).on_key_down(move |ev, window, cx| {
            let first = options.borrow().first().map(|(_, h)| h.clone());
            if let Some(first) = first.filter(|_| ev.keystroke.key == "down") {
                cx.stop_propagation();
                ui::focus::focus_by_keys(&first, window);
            }
        });
        let chips = (!f.picked.is_empty()).then(|| {
            div().id("forward-picked").flex_none().max_h(px(68.)).py(px(2.)).flex().flex_wrap().gap(px(4.)).overflow_y_scroll().children(f.picked.iter().map(|target| {
                let (hover, back, target_of) = (th.c.hover_strong, search_handle.clone(), target.clone());
                div()
                    .id(SharedString::from(format!("forward-chip-{}", target.id)))
                    .h(px(28.))
                    .max_w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(8.))
                    .rounded(radius::CHIP)
                    .bg(th.c.accent_tint)
                    .cursor_pointer()
                    .lit_hover(move |s| s.bg(hover))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.c.ink)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_forward(target_of.clone(), cx);
                        window.focus(&back);
                    }))
                    .child(ui::ellipsis(target.name.clone()).min_w_0().max_w(px(176.)))
                    .child(ui::lucide("x", 13., th.c.ink2).flex_none())
                    .focus_stop(radius::CHIP, None)
                    .ring_inside(px(0.))
            }))
        });
        let (first, back) = (stops.clone(), search_handle);
        let mut list = well(th)
            .id("forward-list")
            .min_h(px(96.))
            .max_h(px(240.))
            .overflow_y_scroll()
            // ↑ on the first chat goes back to the search; the arrows, Home and End move along the others.
            .on_key_down(move |ev, window, cx| {
                if ev.keystroke.key == "up" && first.borrow().first().is_some_and(|(_, h)| h.is_focused(window)) {
                    cx.stop_propagation();
                    ui::focus::focus_by_keys(&back, window);
                }
            })
            .on_key_down(ui::focus::list_keys(&stops));
        if shown.is_empty() {
            let none = if query.is_empty() { t("chat_forward_nowhere") } else { tv("shell_switcher_no_match", &[("query", query.into())]) };
            list = list.child(div().p(px(16.)).text_center().text_size(px(13.)).text_color(th.c.ink2).child(none));
        }
        for (i, target) in shown.into_iter().enumerate() {
            let chosen = f.picked(&target.id);
            let (hover, tint) = (th.c.hover, th.c.accent_tint);
            list = list.child(
                chat_row(&target, me, th)
                    .id(SharedString::from(format!("forward-to-{}", target.id)))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(chosen, |d| d.bg(tint).child(ui::lucide("check", 16., th.c.accent_text).flex_none()))
                    .when(!chosen, |d| d.hover(move |s| s.bg(hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_forward(target.clone(), cx)))
                    .focus_stop(px(8.), None)
                    .ring_inside(px(0.))
                    .listed(&stops, i),
            );
        }
        let refusal = forward::refused_places(&f.request).map(|refused| {
            let line = div().flex().gap(px(6.)).text_size(px(12.)).line_height(relative(1.35)).text_color(th.c.ink2);
            match refused {
                Refused::Rooms => line.child(div().mt(px(1.)).flex_none().child(ui::lucide("lock", 13., th.c.ink2))).child(div().min_w_0().child(t("chat_forward_not_to_rooms"))),
                Refused::Conversations => line.child(div().min_w_0().child(t("chat_forward_not_to_chats"))),
            }
        });
        div().min_h_0().flex().flex_col().gap(px(6.)).child(label).child(search).children(chips).child(list).children(refusal).into_any_element()
    }
}

/// `bg-duvet-card shadow-duvet-well rounded-[11px] p-1`. GPUI draws no inset shadow: its edge, as a hairline border
/// inside its padding.
fn well(th: &Theme) -> gpui::Div {
    div().flex().flex_col().rounded(radius::CONTROL).bg(th.c.card).border_1().border_color(th.c.line).p(px(3.))
}

/// The user's note, a message of its own after the forward: a textarea of two lines, in which Ctrl or Cmd with Enter
/// forwards.
fn forward_note(f: &Forwarding, th: &Theme, window: &Window, cx: &gpui::App) -> AnyElement {
    let handle = f.note.read(cx).focus_handle(cx);
    let focused = handle.is_focused(window);
    let label = div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink2).child(crate::settings::recipes::rich_text(&t("chat_forward_note_label"), FontWeight::NORMAL, None));
    // fieldClass("area"), as BanDialog's reason.
    let area = div()
        .relative()
        .w_full()
        .min_h(px(54.))
        .px(px(11.))
        .py(px(7.))
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(if focused { th.c.accent } else { th.c.line })
        .child(ui::padding_fill(th.c.card, radius::CONTROL - px(1.)))
        .when(focused, |d| d.child(ui::ring(3., th.c.accent_tint, radius::CONTROL).inset(px(-4.))))
        .font_family(faces::SANS)
        .text_size(px(13.5))
        .line_height(relative(1.4))
        .text_color(th.c.ink)
        .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.focus(&handle))
        .child(f.note.clone());
    div().flex_none().flex().flex_col().gap(px(6.)).child(label).child(area).into_any_element()
}

/// A chat's face, its name, and what tells it from another of that name: its Space, or what kind of chat it is.
fn chat_row(target: &Target, me: Option<&str>, th: &Theme) -> gpui::Div {
    let (face, kind) = match &target.place {
        Place::Room { space_name } => {
            let face = div().size(px(24.)).flex_none().flex().items_center().justify_center().rounded(radius::CHIP).bg(th.c.secondary_fill).child(ui::lucide("hash", 15., th.c.ink2));
            (face.into_any_element(), space_name.clone())
        }
        Place::Conversation(c) => match crate::shell::pane::other_member(c, me) {
            Some(other) => (ui::avatar::avatar(SharedString::from(format!("forward-av-{}", target.id)), crate::common::avatar_url(other.user.avatar.as_deref()), &target.name, 24.), t("shell_chat_kind_dm")),
            None => (crate::shell::sidebar::group_mark(24., th), if c.kind == 2 { tv("shell_group_members", &[("count", c.members.len().into())]) } else { t("shell_chat_kind_dm") }),
        },
    };
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(face)
        .child(ui::ellipsis(target.name.clone()).min_w_0().max_w(relative(0.6)).text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(th.c.ink))
        .child(ui::ellipsis(kind).min_w_0().flex_1().text_size(px(12.)).text_color(th.c.ink2))
}

/// How each forward goes: on its way, sent, or why it failed.
fn forward_rows(deliveries: &[Delivery], me: Option<&str>, th: &Theme) -> AnyElement {
    let rows = deliveries.iter().map(|d| {
        let row = chat_row(&d.target, me, th);
        let row = match d.status {
            Status::Sent => row.child(div().flex_none().flex().items_center().gap(px(4.)).text_size(px(12.)).text_color(th.c.ink2).child(ui::lucide("check", 16., th.c.accent_text)).child(t("chat_forward_sent"))),
            Status::Waiting | Status::Sending => row.child(ui::spinner(SharedString::from(format!("forward-spin-{}", d.target.id)), 14., mix_alpha(th.c.ink2, 0.25), th.c.ink2)),
            Status::Failed => row,
        };
        let why = (d.status == Status::Failed).then(|| div().pl(px(34.)).text_size(px(12.)).line_height(relative(1.35)).text_color(th.c.danger).child(d.error.clone()));
        div().px(px(8.)).py(px(6.)).child(row).children(why)
    });
    well(th).id("forward-rows").max_h(px(320.)).overflow_y_scroll().children(rows).into_any_element()
}

// What it lists and what it sends are forward.rs's and forward_send.rs's, with tests of their own: what holds here is how
// they're used.
#[cfg(test)]
mod tests {
    fn code() -> String {
        let dialog = include_str!("forward_dialog.rs").replace("\r\n", "\n");
        dialog[..dialog.find("mod tests {").unwrap()].to_string()
    }

    fn body(name: &str) -> String {
        let code = code();
        let from = &code[code.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("{name}"))..];
        from.split_once("\n    }\n").unwrap().0.to_string()
    }

    #[test]
    fn the_chats_are_searched_and_picked_with_the_keyboard_alone() {
        let open = body("open_forward");
        assert!(open.contains("InputEvent::Submitted") && open.contains(".filter(|_| !query.trim().is_empty())"));
        assert!(open.contains("self.focus_when_drawn(&search, cx);"));
        let places = body("forward_places");
        assert!(places.contains("ev.keystroke.key == \"down\"") && places.contains("ev.keystroke.key == \"up\""));
        assert!(places.contains(".on_key_down(ui::focus::list_keys(&stops))") && places.contains(".listed(&stops, i)"));
        // A picked chat a search hides stays in sight, with a way to take it out, which hands the focus back.
        assert!(places.contains("f.picked.iter().map(") && places.contains("window.focus(&back);"));
    }

    #[test]
    fn where_the_message_cant_go_is_said_beside_the_chats_it_can_go_to() {
        let places = body("forward_places");
        assert!(places.contains("forward::refused_places(&f.request)"));
        assert!(places.contains("Refused::Rooms => ") && places.contains("t(\"chat_forward_not_to_rooms\")") && places.contains("t(\"chat_forward_not_to_chats\")"));
    }

    #[test]
    fn the_message_goes_once_to_each_chat_and_a_retry_sends_the_same_forwards() {
        assert!(body("start_forward").contains(".filter(|f| f.sender.is_none() && !f.picked.is_empty())"));
        assert_eq!(code().matches("forward::delivery_to").count(), 1);
        assert!(body("send_forwards").contains(".filter(|f| f.sending.is_none())"));
        // A conversation gets the message as it is at each try.
        assert!(body("send_forwards").contains("sender.sees(forward::as_it_is(&f.request, "));
        assert!(body("forward_view").contains("t(\"dialog_try_again\")") && body("forward_view").contains("this.send_forwards(cx)"));
    }

    #[test]
    fn it_stays_open_while_theyre_on_their_way_and_lets_go_of_what_didnt_reach_a_conversation_as_it_closes() {
        let close = body("close_forward");
        assert!(close.find(".take_if(|f| f.sending.is_none())").unwrap() < close.find("let_go_of_forwards(&deliveries)").unwrap());
        // Cancel, its × and Esc stop them at once.
        assert!(body("dismiss_forward").contains("Some(stop) => stop.stop(),\n            None => self.close_forward(cx),"));
        assert_eq!(code().matches("this.dismiss_forward(cx)").count(), 3);
        assert!(body("forward_view").contains("let close_outside = !sending && deliveries.is_empty() && f.note.read(cx).text().trim().is_empty();"));
        // One dialog for the app, under the question a verified contact's changed key asks, and the panes' shortcuts wait
        // behind it as behind any other.
        let shell = include_str!("../shell/mod.rs").replace("\r\n", "\n");
        assert!(shell.find(".children(self.forward_view(window, cx))").unwrap() < shell.find(".children(self.confirm_view(window, cx))").unwrap());
        assert!(shell.contains("|| self.forwarding.is_some()"));
    }
}
