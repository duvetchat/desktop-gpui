//! The sign-in pages (routes/(auth)).
pub mod change_email;
pub mod fields;
pub mod forgot_password;
pub mod mascot;
pub mod reset_password;
pub mod result;
pub mod scene;
pub mod sign_in;
pub mod sign_up;
pub mod verify;

use gpui::{Context, Entity, Window};

use crate::auth_form::Focused;
use crate::ui::text_input::{InputEvent, TextInput};

/// What a form page does with its fields' focus, typing and Enter: the mascot watches the focused one.
pub trait FormPage: Sized + 'static {
    fn set_focused(&mut self, focused: Option<Focused>, kind: Focused);
    fn changed(&mut self, _cx: &mut Context<Self>) {}
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

pub fn watch<P: FormPage>(input: &Entity<TextInput>, kind: Focused, window: &mut Window, cx: &mut Context<P>) {
    cx.subscribe_in(input, window, move |this: &mut P, _, ev: &InputEvent, window, cx| {
        match ev {
            InputEvent::Focused => this.set_focused(Some(kind), kind),
            InputEvent::Blurred => this.set_focused(None, kind),
            InputEvent::Changed => this.changed(cx),
            InputEvent::Submitted => this.submit(window, cx),
        }
        cx.notify();
    })
    .detach();
}

/// A field for this page: its placeholder, its `maxlength`, masked for a password.
pub fn input(cx: &mut gpui::App, placeholder: String, max: usize, masked: bool) -> Entity<TextInput> {
    cx.new(|cx| {
        let mut i = TextInput::new(cx, placeholder);
        i.set_max_len(max);
        if masked {
            i.set_masked(true, cx);
        }
        i
    })
}

pub fn text(input: &Entity<TextInput>, cx: &gpui::App) -> String {
    input.read(cx).text().to_string()
}

use gpui::AppContext;
