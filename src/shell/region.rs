//! Parts of the window drawn as views of their own, which GPUI keeps from one frame to the next (`AnyView::cached`)
//! until something in them changes: the sidebar, the Friends view, each pane's chat, and a text room's members column
//! beside it (a group's column is part of its chat).
//!
//! The app's view (`AppView`) still draws each part, through its own methods and with its own context, so the part's
//! listeners act on it as before. A part draws again when:
//! - the app's view notifies, which every change of the store and of the app's own state does: each part observes it;
//! - something in the part asks for it, which goes to the view being drawn (`Window::current_view`): a picture's next
//!   frame, a hover, a scroll, a text box's change;
//! - the windows are refreshed (`refresh_windows`), as voice, video and the e2e engine ask.
//!
//! Any other frame reuses what the part drew last: a GIF's next frame in the chat draws the chat again, and the
//! sidebar and the members column come from the frame before.
//!
//! GPUI draws again every cached view inside one that draws again (`AnyView::prepaint` sets `refreshing` around it),
//! so the parts are never nested: each is placed by the app's view, which draws every frame, and whose own share (the
//! panes' bars, the title strip, the overlays) stays small.

use std::rc::Rc;

use gpui::{AnyElement, AnyView, AppContext, Context, Entity, EntityId, IntoElement, ParentElement, Render, SharedString, StyleRefinement, Styled, Subscription, WeakEntity, Window, div};

use super::AppView;

/// What a part draws: the app's view's element for it.
type Draw = Rc<dyn Fn(&mut AppView, &mut Window, &mut Context<AppView>) -> AnyElement>;

pub(crate) struct Region {
    app: WeakEntity<AppView>,
    /// Set by the app's view as it places the part, each frame: the part uses it only when it draws again.
    draw: Option<Draw>,
    _app_changed: Subscription,
}

impl Region {
    fn new(app: &Entity<AppView>, cx: &mut Context<Self>) -> Self {
        Self { app: app.downgrade(), draw: None, _app_changed: cx.observe(app, |_, _, cx| cx.notify()) }
    }
}

impl Render for Region {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::ui::picture::note_render(window);
        let Some(draw) = self.draw.clone() else {
            log::warn!("[region] drawn before it was placed");
            return div().into_any_element();
        };
        match self.app.update(cx, |app, cx| draw(app, window, cx)) {
            Ok(element) => element,
            Err(_) => div().into_any_element(),
        }
    }
}

/// The parts of the window, and those the app's view placed in the frame it's drawing.
#[derive(Default)]
pub(crate) struct Regions {
    by_key: std::collections::HashMap<SharedString, Entity<Region>>,
    placed: Vec<EntityId>,
}

impl AppView {
    /// The part `key` of the window, in the box `style` gives (GPUI lays a cached view out by that style alone, as a
    /// box with nothing in it), drawn by `draw` when it draws again: `draw`'s element is laid out in that box.
    pub(crate) fn region(&mut self, key: impl Into<SharedString>, style: StyleRefinement, draw: impl Fn(&mut AppView, &mut Window, &mut Context<AppView>) -> AnyElement + 'static, cx: &mut Context<Self>) -> AnyElement {
        let app = cx.entity();
        let region = self.regions.by_key.entry(key.into()).or_insert_with(|| cx.new(|cx| Region::new(&app, cx))).clone();
        region.update(cx, |r, _| r.draw = Some(Rc::new(draw)));
        self.regions.placed.push(region.entity_id());
        AnyView::from(region).cached(style).into_any_element()
    }

    /// As a frame starts: the parts the last frame didn't place go, and those it did are on screen, as GPUI shows them.
    pub(crate) fn regions_drawn(&mut self, window: &Window) {
        let placed = std::mem::take(&mut self.regions.placed);
        self.regions.by_key.retain(|_, r| {
            let kept = placed.contains(&r.entity_id());
            if !kept {
                crate::ui::picture::forget_view(r.entity_id());
            }
            kept
        });
        // A list's fades go with its part: shown again, it opens on its chat, and nothing fades. Its focus goes too.
        self.row_fades.retain(|id, _| placed.contains(id));
        self.list_focus.retain(|id, _| placed.contains(id));
        crate::ui::picture::note_placed(window, &placed);
    }
}

/// The box of a part that fills what it's in.
pub(crate) fn filling() -> StyleRefinement {
    StyleRefinement::default().size_full()
}

/// A part's element filling its box, laid out in it as in a flex row (where the panes' content was).
pub(crate) fn filled(element: AnyElement) -> AnyElement {
    div().size_full().flex().child(element).into_any_element()
}
