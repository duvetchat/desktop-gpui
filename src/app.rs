//! The pages the window shows (routes/): the sign-in pages, the licenses, and the app itself. Each page asks for the
//! next with a `Navigate` event; the router keeps one page at a time, as a full navigation of the source's window. It
//! is the window's root, whose Tab and Shift+Tab walk every page's tab stops (ui::focus).
use gpui::{AnyView, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled, Window, div};

use crate::auth::forgot_password::ForgotPassword;
use crate::auth::reset_password::ResetPassword;
use crate::auth::sign_in::SignIn;
use crate::auth::sign_up::SignUp;
use crate::auth::verify::{Kind, LinkPage};
use crate::storage::Storage;
use crate::theme::theme;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    SignIn,
    SignUp,
    ForgotPassword,
    ResetPassword { token: String },
    Verify { token: String },
    ChangeEmail { token: String, email: String },
    Licenses,
    App,
}

pub struct Navigate(pub Route);

pub struct Router {
    route: Route,
    page: AnyView,
    /// The window's place kept once it rests (MainWindowKeeper's moved), the last move's wait.
    keeping: Option<gpui::Task<()>>,
}

fn open<V: Render + gpui::EventEmitter<Navigate> + 'static>(
    page: Entity<V>,
    window: &mut Window,
    cx: &mut Context<Router>,
) -> AnyView {
    cx.subscribe_in(&page, window, |this, _, ev: &Navigate, window, cx| this.go(ev.0.clone(), window, cx)).detach();
    page.into()
}

impl Router {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // A link the app was opened with (an email's), else app.html's head script: a page with no session goes to
        // sign in.
        let signed_in = Storage::shared().get("duvet_session_token").is_some();
        let route = std::env::args()
            .skip(1)
            .find_map(|a| route_of_link(&a))
            .unwrap_or(if signed_in { Route::App } else { Route::SignIn });
        let page = Self::page_for(&route, window, cx);
        // MainWindowKeeper (desktop#421): the window's place kept on this device once a move or a resize rests, again
        // as the window closes, and as the app quits.
        cx.observe_window_bounds(window, |this: &mut Router, window, cx| {
            this.keeping = Some(cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(crate::window_place::KEEP_AFTER).await;
                let _ = cx.update(|window, _| crate::window_place::keep_now(window));
            }));
        })
        .detach();
        // The system's reduced motion, read again as the window comes forward (motion::read_system).
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                crate::motion::read_system(cx);
            }
        })
        .detach();
        window.on_window_should_close(cx, |window, _| {
            crate::window_place::keep_now(window);
            true
        });
        cx.on_app_quit(|_, _| {
            crate::window_place::keep_last();
            async {}
        })
        .detach();
        Router { route, page, keeping: None }
    }

    fn page_for(route: &Route, window: &mut Window, cx: &mut Context<Self>) -> AnyView {
        match route {
            Route::SignIn => {
                let p = cx.new(|cx| SignIn::new(window, cx));
                open(p, window, cx)
            }
            Route::SignUp => {
                let p = cx.new(|cx| SignUp::new(window, cx));
                open(p, window, cx)
            }
            Route::ForgotPassword => {
                let p = cx.new(|cx| ForgotPassword::new(window, cx));
                open(p, window, cx)
            }
            Route::ResetPassword { token } => {
                let token = Some(token.clone());
                let p = cx.new(|cx| ResetPassword::new(token, window, cx));
                open(p, window, cx)
            }
            Route::Verify { token } => {
                let token = Some(token.clone());
                let p = cx.new(|cx| LinkPage::new(Kind::Verify, token, None, window, cx));
                open(p, window, cx)
            }
            Route::ChangeEmail { token, email } => {
                let (token, email) = (Some(token.clone()), Some(email.clone()));
                let p = cx.new(|cx| LinkPage::new(Kind::ChangeEmail, token, email, window, cx));
                open(p, window, cx)
            }
            Route::App => {
                let p = cx.new(|cx| crate::shell::AppView::new(window, cx));
                open(p, window, cx)
            }
            // Go back takes the window to the page that opened the licenses (sign in, when they were the first).
            Route::Licenses => {
                let p = cx.new(|_| crate::licenses::LicensesPage::new(Route::SignIn));
                open(p, window, cx)
            }
            other => {
                let p = cx.new(|_| Pending(other.clone()));
                open(p, window, cx)
            }
        }
    }

    pub fn go(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.page = if route == Route::Licenses {
            let back = self.route.clone();
            let p = cx.new(|_| crate::licenses::LicensesPage::new(back));
            open(p, window, cx)
        } else {
            Self::page_for(&route, window, cx)
        };
        self.route = route;
        cx.notify();
    }
}

impl Render for Router {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // What has the focus as the frame starts, which a dialog or a menu opening in it hands it back to (#267).
        crate::ui::focus::frame_starts(window, cx);
        div()
            .size_full()
            .bg(theme(cx).c.bg)
            // Every key the window gets is heard first, as the keys are in use from then on (a menu opens on its first
            // item).
            .capture_key_down(|_: &gpui::KeyDownEvent, _, _| crate::ui::focus::keys_used())
            // Tab and Shift+Tab that nothing under the focus took walk the window's tab stops (#338), an open dialog's
            // alone (#267); every press the window gets is heard first, as it takes the keyboard's ring away.
            .on_key_down(|ev: &gpui::KeyDownEvent, window, cx| {
                if let Some(back) = crate::ui::focus::tab_key(&ev.keystroke) {
                    cx.stop_propagation();
                    crate::ui::focus::tab(back, window, cx);
                }
            })
            .child(crate::ui::focus::presses())
            .child(self.page.clone())
    }
}

/// A page whose port isn't in yet.
struct Pending(Route);

impl gpui::EventEmitter<Navigate> for Pending {}

impl Render for Pending {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = theme(cx);
        div().size_full().flex().items_center().justify_center().text_color(th.c.ink2).child(format!("{:?}", self.0))
    }
}

pub fn init(cx: &mut App) {
    crate::ui::text_input::bind_keys(cx);
    crate::ui::message_box::bind_keys(cx);
    crate::shell::bind_keys(cx);
}

/// A page of the app named by a link: `https://duvet.chat/verify?token=…` or `duvet://verify?token=…`, the paths of
/// routes/(auth) and their `.html` names.
pub fn route_of_link(link: &str) -> Option<Route> {
    let rest = link
        .strip_prefix("duvet://")
        .or_else(|| link.strip_prefix("https://duvet.chat/"))
        .or_else(|| link.strip_prefix("http://localhost:5173/"))?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let path = path.trim_matches('/').trim_end_matches(".html");
    let param = |name: &str| {
        query.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (k == name).then(|| percent_decode(v))
        })
    };
    Some(match path {
        "sign-in" => Route::SignIn,
        "sign-up" => Route::SignUp,
        "forgot-password" => Route::ForgotPassword,
        "reset-password" => Route::ResetPassword { token: param("token").unwrap_or_default() },
        "verify" => Route::Verify { token: param("token").unwrap_or_default() },
        "change-email" => Route::ChangeEmail {
            token: param("token").unwrap_or_default(),
            email: param("email").unwrap_or_default(),
        },
        "licenses" => Route::Licenses,
        "app" | "" => Route::App,
        _ => return None,
    })
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        assert_eq!(route_of_link("duvet://verify?token=abc"), Some(Route::Verify { token: "abc".into() }));
        assert_eq!(
            route_of_link("https://duvet.chat/change-email.html?token=t&email=a%40b.co"),
            Some(Route::ChangeEmail { token: "t".into(), email: "a@b.co".into() })
        );
        assert_eq!(route_of_link("https://example.com/verify"), None);
        assert_eq!(percent_decode("100%"), "100%");
    }
}
