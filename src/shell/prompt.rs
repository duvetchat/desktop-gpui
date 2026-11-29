//! PromptDialog and stores/prompt.svelte.ts's promptDialog: asks for a line of text, starting from what there is to
//! change, selected so typing replaces it. OK (or Enter) answers the trimmed text, None when empty; Cancel, Escape or a
//! click outside answers nothing.
use std::rc::Rc;

use gpui::{AnyElement, AppContext, Context, Entity, Focusable, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div};

use crate::i18n::t;
use crate::shell::AppView;
use crate::ui::{self, Size, Variant, text_input::{InputEvent, TextInput}};

pub type Answer = Rc<dyn Fn(&mut AppView, Option<String>, &mut Context<AppView>)>;

pub struct Prompt {
    pub title: String,
    pub input: Entity<TextInput>,
    pub answer: Answer,
}

impl AppView {
    /// promptDialog(message, placeholder, initial): `answer` gets the trimmed text, or None for an empty one or a
    /// cancel.
    pub(crate) fn prompt_dialog(&mut self, title: String, placeholder: String, initial: String, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut i = TextInput::new(cx, placeholder);
            i.set_text(initial, cx);
            i.select_everything(cx);
            i
        });
        cx.subscribe(&input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submitted) {
                this.submit_prompt(cx);
            }
        })
        .detach();
        let handle = input.read(cx).focus_handle(cx);
        window.focus(&handle);
        self.prompt = Some(Prompt { title, input, answer });
        cx.notify();
    }

    fn submit_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.prompt.take() else { return };
        let text = p.input.read(cx).text().trim().to_string();
        (p.answer)(self, (!text.is_empty()).then_some(text), cx);
        cx.notify();
    }

    fn cancel_prompt(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.prompt.take() {
            (p.answer)(self, None, cx);
        }
        cx.notify();
    }

    pub(crate) fn prompt_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.prompt.as_ref()?;
        let field = ui::field(&p.input, false, false, None, window, cx);
        let cancel = ui::button("prompt-cancel", t("dialog_cancel"), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| this.cancel_prompt(cx)));
        let ok = ui::button("prompt-ok", t("dialog_ok"), Variant::Primary, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| this.submit_prompt(cx)));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: p.title.clone().into(),
                    description: None,
                    body: vec![field.into_any_element()],
                    foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), ok.into_any_element()],
                    width: 400.,
                    lead: None,
                    close_outside: true,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| this.cancel_prompt(cx));
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}
