//! Toast and stores/toast.svelte.ts: short notes at the window's bottom centre, the newest lowest, each gone after its
//! time (4 s unless told) or its ×. An error reads in the danger colour with its mark, a success in green with its
//! tick, the rest in ink; one may carry an action, which also dismisses it.
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder, px, relative,
};

use crate::i18n::t;
use crate::shell::AppView;
use crate::theme::theme;
use crate::ui::{self, focus::FocusStop};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Error,
    Success,
    Info,
}

pub type Action = Rc<dyn Fn(&mut AppView, &mut Context<AppView>)>;

pub struct Toast {
    pub id: u64,
    pub message: String,
    pub kind: Kind,
    pub action: Option<(String, Action)>,
}

/// CORNER_MARGIN: the toasts' place above the window's bottom while no call card is there.
pub const CORNER_MARGIN: f32 = 16.;

impl AppView {
    pub(crate) fn toast(&mut self, message: impl Into<String>, kind: Kind, cx: &mut Context<Self>) {
        self.toast_with(message, kind, Duration::from_millis(4000), None, cx);
    }

    pub(crate) fn toast_with(&mut self, message: impl Into<String>, kind: Kind, time: Duration, action: Option<(String, Action)>, cx: &mut Context<Self>) {
        self.next_toast += 1;
        let id = self.next_toast;
        self.toasts.push(Toast { id, message: message.into(), kind, action });
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            let _ = this.update(cx, |this, cx| {
                this.toasts.retain(|x| x.id != id);
                cx.notify();
            });
        })
        .detach();
    }

    fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|x| x.id != id);
        cx.notify();
    }

    pub(crate) fn toasts_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let th = theme(cx).clone();
        let vp = window.viewport_size();
        let mut col = div().absolute().left_0().bottom(px(CORNER_MARGIN)).w(vp.width).px(px(16.)).flex().flex_col().items_center().gap(px(6.));
        for item in &self.toasts {
            let ink = match item.kind {
                Kind::Error => th.c.danger,
                Kind::Success => th.c.alive_text,
                Kind::Info => th.c.ink,
            };
            let id = item.id;
            let mark = match item.kind {
                Kind::Error => Some("circle-alert"),
                Kind::Success => Some("circle-check"),
                Kind::Info => None,
            };
            let hover = th.c.hover;
            // Each comes with toast-in and leaves with its `out:fly` 14 px down (#400).
            col = col.child(crate::motion::surface(
                crate::motion::Surface::Toast,
                SharedString::from(format!("toast-shown-{id}")),
                div()
                    .id(SharedString::from(format!("toast-{id}")))
                    .occlude()
                    .relative()
                    .max_w(px(480.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    // FLOATING_CARD (#808): its edge is a border inside the box, its padding 1 px less, so what's
                    // inside stays (#800).
                    .py(px(8.))
                    .pr(px(7.))
                    .pl(px(13.))
                    .rounded(px(12.))
                    .bg(th.c.card)
                    .shadow(th.shadow.float.clone())
                    .border_1()
                    .border_color(th.c.line)
                    .text_size(px(12.5))
                    .line_height(relative(1.3))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
                    .children(mark.map(|m| ui::lucide(m, 15., ink).flex_none()))
                    .child(div().min_w_0().flex_1().child(item.message.clone()))
                    .when_some(item.action.clone(), |d, (label, run)| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("toast-act-{id}")))
                                .flex_none()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(6.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.c.accent_text)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    run(this, cx);
                                    this.dismiss_toast(id, cx);
                                }))
                                .child(label)
                                .focus_stop(px(6.), None),
                        )
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("toast-x-{id}")))
                            .size(px(20.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .tooltip(ui::tooltip::tip(t("dialog_dismiss"), None))
                            .on_click(cx.listener(move |this, _, _, cx| this.dismiss_toast(id, cx)))
                            .child(ui::lucide("x", 13., th.c.ink2))
                            .focus_stop(px(6.), None),
                    ),
            ));
        }
        // Over every sheet and menu, as the source's toasts are.
        Some(gpui::deferred(col).with_priority(1100).into_any_element())
    }
}
