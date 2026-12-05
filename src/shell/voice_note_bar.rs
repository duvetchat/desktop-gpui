//! VoiceNoteBar: the playback bar at the sidebar's foot while a voice note plays (the mobile app's playback_bar.dart).
//! A line of progress on top, which a press seeks along; play or pause; what plays (an audio file's name, else its
//! author) with its room and how far it is; its speed, the volume, and Stop. It draws nothing while nothing plays. A
//! right-click offers its play button, its Stop, and the message the note is in (#445).
use std::rc::Rc;

use gpui::{AnyElement, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, StatefulInteractiveElement, Styled, canvas, div, px, relative};

use crate::audio::decode::format_duration;
use crate::chat::voice_notes as vn;
use crate::i18n::{Arg, t, tv};
use crate::shell::{AppView, SharedMenu, menu_handler};
use crate::theme::{radius, theme};
use crate::ui::{self, LitHover, focus::FocusStop};

impl AppView {
    pub(super) fn voice_note_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let note = vn::note()?;
        let th = theme(cx).clone();
        let progress = if note.duration > 0. { (note.current / note.duration).clamp(0., 1.) } else { 0. };
        let duration = note.duration;
        let line_bounds = Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
        // A note that ends takes its bar away, and the bar's menu with it. Its stops open it from the menu key too, as the
        // keyboard's contextmenu goes up to the bar's ContextMenu.
        let menu: SharedMenu = Rc::new(crate::chat::context_menus::on_right_click(cx.entity().downgrade(), |_, _, _| {
            use crate::chat::context_menus::Item;
            let Some(note) = vn::note() else { return vec![] };
            let own = vec![Item::new(if note.playing { "pause" } else { "play" }, t(if note.playing { "media_pause" } else { "media_play" }), |_, _, _| vn::toggle()), Item::new("square", t("media_stop"), |_, _, _| vn::stop())];
            let jump = note.link.map(|link| vec![Item::new("message-square-share", t("chat_jump_to_message"), move |this, _, cx| this.jump_to_link(&link, cx))]).unwrap_or_default();
            vec![own, jump]
        }));
        let line = {
            let b = line_bounds.clone();
            let hover_strong = th.c.hover_strong;
            div()
                .id("note-bar-line")
                .group("note-bar-line")
                .relative()
                .h(px(8.))
                .cursor_pointer()
                .overflow_hidden()
                .rounded_t(px(14.))
                .child(canvas(move |at, _, _| b.set(at), |_, _, _, _| {}).absolute().size_full())
                .child(div().absolute().left_0().right_0().top_0().h(px(2.)).bg(hover_strong).group_hover("note-bar-line", |s| s.h(px(4.))))
                .child(div().absolute().left_0().top_0().h(px(2.)).w(relative(progress as f32)).bg(th.c.accent).group_hover("note-bar-line", |s| s.h(px(4.))))
                .on_mouse_down(MouseButton::Left, move |ev, _, _| {
                    if duration <= 0. {
                        return;
                    }
                    let at = line_bounds.get();
                    let ratio = (f32::from(ev.position.x - at.origin.x) / f32::from(at.size.width).max(1.)).clamp(0., 1.) as f64;
                    vn::seek(ratio * duration);
                })
                // A slider with tabindex 0 (lib/seek-keys.ts): the arrows seek five seconds, Home and End to the ends.
                .on_key_down(|ev, _, cx| {
                    let Some(note) = vn::note() else { return };
                    if let Some(to) = seek_key(ev.keystroke.key.as_str(), note.current, note.duration) {
                        cx.stop_propagation();
                        vn::seek(to);
                    }
                })
                // The app's ring 2 px inside its edge (-outline-offset-2), round its top corners.
                .focus_stop(px(0.), None)
                .mark(ui::focus_ring_inside(px(0.), px(0.), th.c.accent).rounded_t(px(14.)))
                .menu(menu_handler(menu.clone()))
        };
        let play = div()
            .id("note-bar-play")
            .size(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .bg(th.c.accent)
            .shadow(th.shadow.control.clone())
            .cursor_pointer()
            .hover(|s| s.opacity(0.94))
            .tooltip(ui::tooltip::tip(if note.playing { t("media_pause") } else { t("media_play") }, None))
            .on_click(|_, _, _| vn::toggle())
            .child(ui::lucide(if note.playing { "pause-filled" } else { "play-filled" }, 14., th.c.on_accent))
            .focus_stop(px(10.), None)
            .menu(menu_handler(menu.clone()));
        let name = note.filename.clone().unwrap_or_else(|| if note.author_name.is_empty() { t("shell_unknown_person") } else { note.author_name.clone() });
        let place = note.channel_name.clone().unwrap_or_else(|| t("chat_search_room_unknown"));
        let shown = if note.playing || note.current > 0. { note.current } else { note.duration };
        let times = format!("{} / {}", format_duration(shown), format_duration(note.duration));
        // The template's line break after the dot collapses: "general ·0:03 / 0:06".
        let detail = if place.is_empty() { times } else { format!("{place} ·{times}") };
        let rate = vn::rate_of(&note.attachment_id);
        let rid = note.attachment_id.clone();
        let (hover, hover_ink) = (th.c.hover, th.c.ink);
        let rate_button = div()
            .id("note-bar-rate")
            .flex_none()
            .h(px(22.))
            .px(px(6.))
            .flex()
            .items_center()
            .rounded(radius::CHIP)
            .cursor_pointer()
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.c.ink2)
            .lit_hover(move |s| s.bg(hover).text_color(hover_ink))
            .tooltip(ui::tooltip::tip(tv("media_playback_speed", &[("rate", Arg::Num(rate as f64))]), None))
            .on_click(move |_, _, _| vn::cycle_rate(&rid))
            .child(tv("media_playback_rate", &[("rate", Arg::Num(rate as f64))]))
            .focus_stop(radius::CHIP, None)
            .menu(menu_handler(menu.clone()));
        let volume = ui::volume::volume_control("note-bar-volume", vn::volume(), 80., Rc::new(|v, _, _| vn::set_volume(v)), cx);
        let stop = div()
            .id("note-bar-stop")
            .size(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .tooltip(ui::tooltip::tip(t("media_stop"), None))
            .on_click(|_, _, _| vn::stop())
            .child(ui::lucide("x", 14., th.c.ink2))
            .focus_stop(px(8.), None)
            .menu(menu_handler(menu.clone()));
        Some(
            div()
                .on_mouse_down(MouseButton::Right, menu_handler(menu))
                .mx(px(10.))
                .mb(px(8.))
                .flex_none()
                .rounded(px(14.))
                .bg(th.c.sb_card)
                .shadow(th.shadow.raised.clone())
                .child(line)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .pr(px(6.))
                        .pb(px(8.))
                        .pl(px(8.))
                        .child(play)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(1.))
                                .overflow_hidden()
                                .child(one_line(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(th.c.ink).child(name), 13.))
                                .child(one_line(div().text_size(px(11.5)).text_color(th.c.ink2).child(detail), 11.5)),
                        )
                        .child(rate_button)
                        .child(volume)
                        .child(stop),
                )
                .into_any_element(),
        )
    }
}

/// seekTo (lib/seek-keys.ts): where a key on the seek line goes, five seconds a press, Home and End the ends; None for
/// another key, or a note whose length isn't known.
fn seek_key(key: &str, current: f64, duration: f64) -> Option<f64> {
    if !(duration > 0.) {
        return None;
    }
    match key {
        "right" | "up" => Some((current + 5.).min(duration)),
        "left" | "down" => Some((current - 5.).max(0.)),
        "home" => Some(0.),
        "end" => Some(duration),
        _ => None,
    }
}

/// One line cut with an ellipsis at its box's width. GPUI 0.2.2 keeps a no-wrap text's first measure, which its layout
/// takes before the box has a width, so a no-wrap ellipsis in a flex column clips instead; a text clamped to one line
/// is measured again at each width.
fn one_line(text: gpui::Div, size: f32) -> gpui::Div {
    text.w_full().h(px(size * 1.25)).line_height(px(size * 1.25)).overflow_hidden().line_clamp(1).text_ellipsis()
}

#[cfg(test)]
mod tests {
    use super::*;

    // seek-keys.test.ts: the seek line's arrows move five seconds within the note, Home and End go to its ends, and
    // nothing moves for another key or a note whose length isn't known.
    #[test]
    fn the_seek_lines_keys_move_five_seconds_within_the_note() {
        assert_eq!(seek_key("right", 10., 60.), Some(15.));
        assert_eq!(seek_key("up", 58., 60.), Some(60.));
        assert_eq!(seek_key("left", 10., 60.), Some(5.));
        assert_eq!(seek_key("down", 3., 60.), Some(0.));
        assert_eq!(seek_key("home", 30., 60.), Some(0.));
        assert_eq!(seek_key("end", 30., 60.), Some(60.));
        assert_eq!(seek_key("enter", 30., 60.), None);
        for unknown in [0., f64::NAN] {
            assert_eq!(seek_key("right", 0., unknown), None);
        }
    }
}
