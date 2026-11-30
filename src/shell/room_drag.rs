//! ChannelsSidebar's drag and drop: a room or a category dragged to another place in its Space's column, which the API
//! takes as its new place (`PATCH …/rooms/:id`, `position` and, for a room, `parent_id`). Only with Manage Channels in
//! it, which the API checks.
//!
//! The rows are the column's, in its order (sidebarItems): the top level's rooms, then each category and its open
//! rooms. Over a category the top third drops above it, the bottom third below it and the middle into it; over a room,
//! its top half above and its bottom half below. Past the last row, at the top level's end.
use std::rc::Rc;

use gpui::{AppContext as _, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, prelude::FluentBuilder, px};

use crate::model::GatewayRoom;
use crate::shell::AppView;
use crate::theme::theme;

pub const ROOM_CATEGORY: u8 = 3;

/// Where over a row a drop lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropPos {
    Above,
    Below,
    Into,
}

/// A row of the column: a room (in its category, if it's in one) or a category.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub category: bool,
    pub position: i64,
    /// The category a room is in.
    pub parent: Option<String>,
}

/// What's being dragged: a room or a category of a Space.
#[derive(Clone, Debug)]
pub struct RoomDrag {
    pub space: String,
    pub room: String,
    pub name: String,
    pub category: bool,
}

/// The row a drag is over (its index, `items.len()` for past the last), and where.
#[derive(Clone, Debug, PartialEq)]
pub struct DragOver {
    pub space: String,
    pub index: usize,
    pub pos: DropPos,
}

/// The column's rows from a Space's rooms: the top level by position, then each category by position with its rooms
/// (a folded one's left out).
pub fn items(rooms: &[GatewayRoom], open: impl Fn(&str) -> bool) -> Vec<Item> {
    let is_cat = |id: &str| rooms.iter().any(|c| c.id == id && c.kind == ROOM_CATEGORY);
    let item = |r: &GatewayRoom| Item { id: r.id.clone(), category: r.kind == ROOM_CATEGORY, position: r.position, parent: r.parent_id.clone().filter(|p| is_cat(p)) };
    let mut top: Vec<&GatewayRoom> = rooms.iter().filter(|r| r.kind != ROOM_CATEGORY && r.parent_id.as_deref().map(|p| !is_cat(p)).unwrap_or(true)).collect();
    top.sort_by_key(|r| r.position);
    let mut cats: Vec<&GatewayRoom> = rooms.iter().filter(|r| r.kind == ROOM_CATEGORY).collect();
    cats.sort_by_key(|r| r.position);
    let mut out: Vec<Item> = top.into_iter().map(item).collect();
    for c in cats {
        out.push(item(c));
        if open(&c.id) {
            let mut inside: Vec<&GatewayRoom> = rooms.iter().filter(|r| r.parent_id.as_deref() == Some(c.id.as_str()) && r.kind != ROOM_CATEGORY).collect();
            inside.sort_by_key(|r| r.position);
            out.extend(inside.into_iter().map(item));
        }
    }
    out
}

/// handleDragOver: where over row `index` a drop at `y` (from the row's top, of `height`) lands; for a dragged category,
/// nothing over its own header or rooms, and over a room inside another category, under that category's last room.
pub fn drag_over(items: &[Item], dragged: &str, index: usize, y: f32, height: f32) -> Option<(usize, DropPos)> {
    let item = items.get(index)?;
    let pos = if item.category {
        if y < height / 3. {
            DropPos::Above
        } else if y > height * 2. / 3. {
            DropPos::Below
        } else {
            DropPos::Into
        }
    } else if y < height / 2. {
        DropPos::Above
    } else {
        DropPos::Below
    };
    let dragging_category = items.iter().any(|i| i.id == dragged && i.category);
    if dragging_category {
        let category = item.parent.as_deref();
        if item.id == dragged || category == Some(dragged) {
            return None;
        }
        if let Some(c) = category {
            let last = items.iter().rposition(|i| i.parent.as_deref() == Some(c))?;
            return Some((last, DropPos::Below));
        }
    }
    Some((index, pos))
}

/// topLevelEnd: past the top level's last room or category, the dragged one aside.
pub fn top_level_end(rooms: &[Item], moving: &str) -> i64 {
    rooms.iter().filter(|c| c.parent.is_none() && c.id != moving).map(|c| c.position).max().unwrap_or(-1) + 1
}

/// categoryDropPosition: a category dropped above or below a room goes right after the room's category when it's in
/// one (a category can't go inside another), else above or below the room itself.
pub fn category_drop_position(rooms: &[Item], room: &Item, below: bool) -> i64 {
    if let Some(c) = room.parent.as_deref().and_then(|p| rooms.iter().find(|r| r.id == p)) {
        return c.position + 1;
    }
    if below { room.position + 1 } else { room.position }
}

/// handleDrop: the dragged one's new category (None: the top level) and place, or none when it doesn't move. `all` is
/// every room and category of the Space (a folded category's rooms included), `items` the rows shown.
pub fn drop_place(all: &[Item], items: &[Item], dragged: &str, target: usize, pos: DropPos) -> Option<(Option<String>, i64)> {
    let src = all.iter().find(|i| i.id == dragged)?;
    let (mut parent, position) = if target >= items.len() {
        (None, top_level_end(all, dragged))
    } else {
        let t = items.get(target)?;
        if t.id == dragged {
            return None;
        }
        if t.category && pos == DropPos::Into && !src.category {
            (Some(t.id.clone()), 0)
        } else if t.category {
            (None, if pos == DropPos::Above { t.position } else { t.position + 1 })
        } else if src.category {
            if t.parent.as_deref() == Some(dragged) {
                return None;
            }
            (t.parent.clone(), category_drop_position(all, t, pos != DropPos::Above))
        } else {
            (t.parent.clone(), if pos == DropPos::Above { t.position } else { t.position + 1 })
        }
    };
    // Categories always stay at the top level.
    if src.category {
        parent = None;
    }
    if src.parent == parent && src.position == position {
        return None;
    }
    Some((parent, position))
}

/// What follows the pointer while a room is dragged: its name on a small card.
pub struct RoomDragView {
    pub name: SharedString,
    pub category: bool,
}

impl Render for RoomDragView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = theme(cx);
        div()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(th.c.card)
            .shadow(th.shadow.float.clone())
            .text_size(px(13.))
            .text_color(th.c.ink)
            .child(if self.category { self.name.to_uppercase().into() } else { self.name.clone() })
    }
}

impl AppView {
    /// A row as a place to drag and drop rooms: it drags when the user may move it (Manage Channels), and shows where a
    /// drop over it lands (a line above or below it, a ring round a category it would go into).
    pub(crate) fn drag_row(&mut self, inner: gpui::AnyElement, space: &str, room: &GatewayRoom, index: usize, can_drag: bool, rows: Rc<Vec<Item>>, cx: &mut Context<Self>) -> gpui::AnyElement {
        use gpui::{InteractiveElement, StatefulInteractiveElement};
        let th = theme(cx).clone();
        let over = self.room_drag_over.clone().filter(|o| o.space == space && o.index == index && cx.has_active_drag());
        let category = room.kind == ROOM_CATEGORY;
        let drag = RoomDrag { space: space.to_string(), room: room.id.clone(), name: room.name.clone(), category };
        let sp = space.to_string();
        let sp2 = space.to_string();
        let rows2 = rows.clone();
        let mut row = div()
            .id(SharedString::from(format!("drag-{}", room.id)))
            .relative()
            .on_drag_move(cx.listener(move |this, ev: &gpui::DragMoveEvent<RoomDrag>, _, cx| {
                let d = ev.drag(cx).clone();
                if d.space != sp || !ev.bounds.contains(&ev.event.position) {
                    return;
                }
                let y = f32::from(ev.event.position.y - ev.bounds.origin.y);
                let next = drag_over(&rows, &d.room, index, y, f32::from(ev.bounds.size.height)).map(|(index, pos)| DragOver { space: sp.clone(), index, pos });
                if this.room_drag_over != next {
                    this.room_drag_over = next;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |this, d: &RoomDrag, _, cx| {
                let Some(o) = this.room_drag_over.clone().filter(|o| o.space == sp2) else { return };
                let _ = &rows2;
                this.drop_room(d, o.index, o.pos, cx);
            }))
            .child(inner);
        if can_drag {
            row = row.on_drag(drag, |d, _, _, cx| cx.new(|_| RoomDragView { name: d.name.clone().into(), category: d.category }));
        }
        if let Some(o) = over {
            let bar = |top: bool| {
                let b = div().absolute().left_0().right_0().h(px(2.)).rounded(px(1.)).bg(th.c.accent);
                if top { b.top(px(-1.)) } else { b.bottom(px(-1.)) }
            };
            row = match o.pos {
                DropPos::Above => row.child(bar(true)),
                DropPos::Below => row.child(bar(false)),
                DropPos::Into => row.child(crate::ui::ring(1., th.c.accent, px(6.)).top_0().left_0().right_0().bottom_0()),
            };
        }
        row.into_any_element()
    }

    /// The strip past the last row: a drop there goes to the top level's end.
    pub(crate) fn drag_end_strip(&mut self, space: &str, count: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        use gpui::{InteractiveElement, StatefulInteractiveElement};
        let th = theme(cx).clone();
        let lit = self.room_drag_over.as_ref().is_some_and(|o| o.space == space && o.index == count) && cx.has_active_drag();
        let (sp, sp2) = (space.to_string(), space.to_string());
        div()
            .id(SharedString::from(format!("drag-end-{space}")))
            .h(px(if cx.has_active_drag() { 24. } else { 0. }))
            .rounded(px(4.))
            .when(lit, |d| d.bg(th.c.accent_tint))
            .on_drag_move(cx.listener(move |this, ev: &gpui::DragMoveEvent<RoomDrag>, _, cx| {
                let d = ev.drag(cx);
                if d.space != sp || !ev.bounds.contains(&ev.event.position) {
                    return;
                }
                let next = Some(DragOver { space: sp.clone(), index: count, pos: DropPos::Below });
                if this.room_drag_over != next {
                    this.room_drag_over = next;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |this, d: &RoomDrag, _, cx| {
                if d.space == sp2 {
                    this.drop_room(d, count, DropPos::Below, cx);
                }
            }))
            .into_any_element()
    }

    /// handleDrop: the room's new place sent to the API; a refusal says so.
    pub(crate) fn drop_room(&mut self, drag: &RoomDrag, target: usize, pos: DropPos, cx: &mut Context<Self>) {
        self.room_drag_over = None;
        let st = crate::store::store(cx).read(cx).state.clone();
        let Some(space) = st.space(&drag.space) else { return };
        let all = items(&space.rooms, |_| true);
        let shown = items(&crate::permissions::shown_rooms(space).into_iter().cloned().collect::<Vec<_>>(), |id| self.space_tree.is_category_open(id));
        cx.notify();
        let Some((parent, position)) = drop_place(&all, &shown, &drag.room, target, pos) else { return };
        let mut body = serde_json::json!({ "position": position });
        if !drag.category {
            body["parent_id"] = parent.map(serde_json::Value::String).unwrap_or(serde_json::Value::Null);
        }
        let path = format!("/api/spaces/{}/rooms/{}", drag.space, drag.room);
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::request("PATCH", &path, Some(&body), crate::api::ANSWER_MS) }).await;
            if let Err(e) = res {
                let _ = this.update(cx, |this, cx| this.toast(crate::api::api_error(&e, &crate::i18n::t("shell_room_move_failed")), crate::ui::toast::Kind::Error, cx));
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, kind: u8, position: i64, parent: Option<&str>) -> GatewayRoom {
        GatewayRoom { id: id.into(), kind, position, parent_id: parent.map(str::to_string), name: id.into(), ..Default::default() }
    }

    fn space() -> Vec<GatewayRoom> {
        vec![room("a", 1, 0, None), room("b", 2, 1, None), room("cat", 3, 2, None), room("c", 1, 0, Some("cat")), room("d", 1, 1, Some("cat")), room("cat2", 3, 3, None), room("e", 1, 0, Some("cat2"))]
    }

    #[test]
    fn the_rows_are_the_columns() {
        let rows = items(&space(), |_| true);
        assert_eq!(rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["a", "b", "cat", "c", "d", "cat2", "e"]);
        // A folded category shows no rooms.
        let rows = items(&space(), |id| id != "cat");
        assert_eq!(rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["a", "b", "cat", "cat2", "e"]);
    }

    #[test]
    fn where_over_a_row_a_drop_lands() {
        let rows = items(&space(), |_| true);
        // A category's thirds, a room's halves.
        assert_eq!(drag_over(&rows, "a", 2, 5., 36.), Some((2, DropPos::Above)));
        assert_eq!(drag_over(&rows, "a", 2, 18., 36.), Some((2, DropPos::Into)));
        assert_eq!(drag_over(&rows, "a", 2, 30., 36.), Some((2, DropPos::Below)));
        assert_eq!(drag_over(&rows, "a", 3, 10., 36.), Some((3, DropPos::Above)));
        // A dragged category: nothing over itself or its rooms; over another's room, under that one's last room.
        assert_eq!(drag_over(&rows, "cat", 3, 10., 36.), None);
        assert_eq!(drag_over(&rows, "cat", 2, 10., 36.), None);
        assert_eq!(drag_over(&rows, "cat2", 3, 10., 36.), Some((4, DropPos::Below)));
    }

    #[test]
    fn drops_give_the_sources_places() {
        let all = items(&space(), |_| true);
        let rows = all.clone();
        // A room into a category: its first place.
        assert_eq!(drop_place(&all, &rows, "a", 5, DropPos::Into), Some((Some("cat2".into()), 0)));
        // Below a room inside a category: that category, after it.
        assert_eq!(drop_place(&all, &rows, "a", 3, DropPos::Below), Some((Some("cat".into()), 1)));
        // Above a category: the top level, its place.
        assert_eq!(drop_place(&all, &rows, "c", 2, DropPos::Above), Some((None, 2)));
        // Past the last row: the top level's end, the dragged one aside.
        assert_eq!(drop_place(&all, &rows, "c", rows.len(), DropPos::Below), Some((None, 4)));
        // A category over a room of another category goes right after that category (and not at all where it is).
        assert_eq!(drop_place(&all, &rows, "cat", 6, DropPos::Above), Some((None, 4)));
        assert_eq!(drop_place(&all, &rows, "cat2", 3, DropPos::Above), None);
        // Over a room of its own category it has nowhere to go; nor does a drop on itself or where it is.
        assert_eq!(drop_place(&all, &rows, "cat", 3, DropPos::Above), None);
        assert_eq!(drop_place(&all, &rows, "a", 0, DropPos::Below), None);
        assert_eq!(drop_place(&all, &rows, "b", 0, DropPos::Below), None);
    }
}
