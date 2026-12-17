//! Vertical Shorts viewer. One player owns the active Short, adjacent items
//! are thumbnails until the user navigates to them.
use super::{App, widgets, yt_feed, yt_nav::Route, yt_player};
use crate::{
    theme::{self, icon},
    yt::{Slot, VideoItem},
};
use egui::{Align2, Color32, Rect, Sense, Ui, pos2, vec2};

#[derive(Default)]
pub(super) struct Reel {
    last_event: Option<f64>,
    delta: f32,
    consumed: bool,
    pending: Option<bool>,
    slide: Option<(f64, f32)>,
    pub(super) expanded: bool,
}

impl Reel {
    pub(super) fn clear_pending(&mut self) {
        self.pending = None;
        self.slide = None;
    }

    fn accumulate(&mut self, now: f64, delta: f32) {
        if self.last_event.is_none_or(|t| now - t > 0.18) {
            self.consumed = false;
            self.delta = 0.0;
        }
        self.last_event = Some(now);
        self.delta += delta;
        if !self.consumed && self.delta.abs() >= 36.0 {
            self.pending = Some(self.delta < 0.0);
            self.consumed = true;
        }
    }

    pub(super) fn wheel(&mut self, raw: &mut egui::RawInput) {
        let now = raw.time.unwrap_or_default();
        raw.events.retain(|event| {
            let egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            if !modifiers.is_none() || delta.y.abs() <= delta.x.abs() {
                return true;
            }
            let scale = if *unit == egui::MouseWheelUnit::Point {
                1.0
            } else {
                40.0
            };
            self.accumulate(now, delta.y * scale);
            false
        });
    }
}

fn frame_rect(bounds: Rect) -> Rect {
    let h = (bounds.height() - 36.0)
        .max(1.0)
        .min((bounds.width() - 84.0).max(1.0) * 16.0 / 9.0);
    let center = pos2(bounds.center().x - 30.0, bounds.top() + 4.0 + h * 0.5);
    Rect::from_center_size(center, vec2(h * 9.0 / 16.0, h))
}

fn neighbor(items: &[VideoItem], id: &str, next: bool) -> Option<usize> {
    let at = items.iter().position(|i| i.id == id);
    match (at, next) {
        (None, true) if !items.is_empty() => Some(0),
        (Some(index), true) if index + 1 < items.len() => Some(index + 1),
        (Some(index), false) => index.checked_sub(1),
        _ => None,
    }
}

impl App {
    fn yt_reel_open(&mut self, id: String) {
        self.yt_nav.reel(id);
        self.yt_enter(false);
    }

    pub(super) fn yt_reel_step(&mut self, ctx: &egui::Context, next: bool) {
        let Some(items) = &self.yt_shorts else { return };
        let Some(index) = self.yt_watch_id().and_then(|id| neighbor(items, id, next)) else {
            return;
        };
        self.yt_reel_open(items[index].id.clone());
        self.yt_reel.slide = Some((ctx.input(|i| i.time), if next { 1.0 } else { -1.0 }));
        ctx.request_repaint();
    }
}

fn round(ui: &Ui, p: egui::Pos2, name: &str, glyph: char) -> egui::Response {
    let rect = Rect::from_center_size(p, vec2(48.0, 48.0));
    let resp = widgets::named(
        ui.interact(
            rect,
            ui.scope_id().with(("short-button", name)),
            Sense::click(),
        ),
        name,
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(name);
    let hover = theme::anim_bool(
        ui.ctx(),
        resp.id.with("hover"),
        resp.hovered() || resp.has_focus(),
        0.12,
    );
    ui.painter()
        .circle_filled(p, 24.0, theme::glass(0.12 + 0.10 * hover));
    match glyph {
        icon::ELLIPSIS_VERTICAL => {
            let stroke = egui::Stroke::new(1.8, theme::text());
            let bubble = Rect::from_center_size(p - vec2(0.0, 1.0), vec2(20.0, 16.0));
            ui.painter()
                .rect_stroke(bubble, 4, stroke, egui::StrokeKind::Middle);
            ui.painter()
                .line_segment([p + vec2(-5.0, 7.0), p + vec2(-5.0, 11.0)], stroke);
            ui.painter()
                .line_segment([p + vec2(-5.0, 11.0), p + vec2(0.0, 7.0)], stroke);
            for (y, length) in [(-3.0, 10.0), (1.0, 6.0)] {
                ui.painter()
                    .hline(p.x - 5.0..=p.x - 5.0 + length, p.y + y, stroke);
            }
        }
        icon::CHEVRON_UP | icon::CHEVRON_DOWN => {
            let d = if glyph == icon::CHEVRON_UP { -1.0 } else { 1.0 };
            let tip = p + vec2(0.0, d * 9.0);
            for (x, y) in [(0.0, -9.0), (-8.0, 1.0), (8.0, 1.0)] {
                ui.painter()
                    .line_segment([tip, p + vec2(x, y * d)], (1.8, theme::text()));
            }
        }
        _ => widgets::icon_at(ui, p, glyph, 22.0, theme::text()),
    }
    resp
}

pub(super) fn show(app: &mut App, ui: &mut Ui, frame: &mut eframe::Frame) {
    if app.yt_shorts.is_none()
        && let Some(home) = app.yt_home.as_ref()
        && home.items.iter().any(|it| it.short)
    {
        app.yt_reel_pager = home.shelf.clone();
        app.yt_shorts = Some(home.items.iter().filter(|it| it.short).cloned().collect());
    }
    if app.yt_shorts.is_none() && !app.yt_requests.waiting(Slot::Feed) {
        app.yt_request(crate::backend::Req::YtShorts("#shorts".into()));
    }
    if app.yt_nav.current == Route::Shorts {
        if let Some(first) = app.yt_shorts.as_ref().and_then(|items| items.first()) {
            app.yt_reel_open(first.id.clone());
        } else {
            if app.yt_shorts.is_some() {
                if yt_feed::empty(
                    ui,
                    icon::PLAY,
                    crate::tr!("yt-empty"),
                    crate::tr!("ui-try-again"),
                ) {
                    app.yt_enter(true);
                }
            } else {
                let portrait = frame_rect(ui.available_rect_before_wrap());
                ui.painter().rect_filled(portrait, crate::preset::active().app.card_radius, theme::glass(0.08));
                for i in 0..4 {
                    ui.painter().circle_filled(
                        portrait.right_bottom() + vec2(36., -32. - i as f32 * 60.), 21., theme::glass(0.09),
                    );
                }
            }
            return;
        }
    }
    if let Some(next) = app.yt_reel.pending.take() {
        app.yt_reel_step(ui.ctx(), next);
    }

    let viewport = ui.available_rect_before_wrap();
    let mut area = viewport;
    if app.yt_comments.open {
        let width = (viewport.width() * 0.34)
            .clamp(340.0, 462.0)
            .min(viewport.width());
        if viewport.width() >= 760.0 {
            area.max.x -= width + 12.0;
        }
        let panel = viewport.with_min_x(viewport.right() - width);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(panel));
        child.set_clip_rect(ui.clip_rect().intersect(panel));
        egui::Frame::new()
            .fill(theme::glass(0.06))
            .corner_radius(14)
            .inner_margin(12)
            .show(&mut child, |ui| {
                ui.set_min_height((panel.height() - 24.0).max(1.0));
                let close = pos2(ui.max_rect().right() - 24.0, ui.min_rect().top() + 24.0);
                if round(ui, close, crate::tr!("ui-close"), icon::X).clicked() {
                    app.yt_comments.open = false;
                }
                ui.add_space(48.0);
                egui::ScrollArea::vertical()
                    .id_salt(("yt-short-comments", app.yt_watch_id()))
                    .show(ui, |ui| {
                        super::comments::youtube::show(app, ui);
                    });
            });
        if viewport.width() < 760.0 {
            return;
        }
    }
    // Sliding cards and neighboring thumbnails belong below the fixed toolbar.
    ui.set_clip_rect(ui.clip_rect().intersect(area));
    let mut rect = frame_rect(area);
    if let Some((start, sign)) = app.yt_reel.slide {
        let t = ((ui.input(|i| i.time) - start) / theme::secs(0.22).max(0.001)) as f32;
        if t < 1.0 {
            rect = rect.translate(vec2(
                0.0,
                sign * (rect.height() + 16.0) * (1.0 - theme::ease_out(t)),
            ));
            ui.ctx().request_repaint();
        } else {
            app.yt_reel.slide = None;
        }
    }
    if !app.yt_requests.waiting(Slot::Shelf)
        && let Some(items) = &app.yt_shorts
        && let Some(id) = app.yt_watch_id()
        && items.iter().rev().take(5).any(|item| item.id == id)
        && let Some(request) = app.yt_reel_pager.request(None)
    {
        app.yt_request(crate::backend::Req::YtShelf(request));
    }
    let Some(id) = app.yt_watch_id() else { return };
    let items = app.yt_shorts.as_deref().unwrap_or_default();
    let previous = neighbor(items, id, false);
    let next = neighbor(items, id, true);
    let mut step = None;
    for (forward, index, label, glyph, sign) in [
        (
            false,
            previous,
            crate::tr!("yt-previous-short"),
            icon::CHEVRON_UP,
            -1.0,
        ),
        (
            true,
            next,
            crate::tr!("yt-next-short"),
            icon::CHEVRON_DOWN,
            1.0,
        ),
    ] {
        if let Some(index) = index {
            let peek = rect.translate(vec2(0.0, sign * (rect.height() + 16.0)));
            if ui.is_rect_visible(peek) {
                yt_feed::thumbnail(ui, &items[index], peek);
                if ui
                    .interact(peek, ui.scope_id().with(("peek", forward)), Sense::click())
                    .clicked()
                {
                    step = Some(forward);
                }
            }
            let p = pos2(area.right() - 34.0, area.center().y + sign * 33.0);
            if round(ui, p, label, glyph).clicked() {
                step = Some(forward);
            }
        }
    }

    if app.yt_failed.is_some() {
        if let Some(forward) = step {
            app.yt_reel_step(ui.ctx(), forward);
        } else {
            super::pages::yt_error(app, ui);
        }
        return;
    }
    if app.yt_watch.is_none() && !app.yt_active() {
        ui.painter().rect_filled(rect, 12, Color32::BLACK);
        if let Some(item) = items.iter().find(|item| item.id == id) {
            yt_feed::thumbnail(ui, item, rect);
        }
        yt_player::loading_line(ui, rect);
    } else {
        yt_player::show(app, ui, frame, rect);
    }

    let mut rating_click = None;
    let mut channel = None;
    if let Some(watch) = &app.yt_watch {
        let outside = rect.left() - area.left() > 276.0;
        let (x, width, color) = if outside {
            (
                area.left() + 10.0,
                (rect.left() - area.left() - 36.0).min(476.0),
                theme::text(),
            )
        } else {
            super::shell::smooth_vgradient(
                ui.painter(),
                rect.with_min_y(rect.bottom() - 164.0),
                Color32::TRANSPARENT,
                Color32::from_black_alpha(185),
            );
            (rect.left() + 14.0, rect.width() - 28.0, Color32::WHITE)
        };
        let title = widgets::galley_wrapped(
            ui,
            &watch.title,
            theme::semibold(if outside { 18.0 } else { 15.0 }),
            color,
            width.max(1.0),
            2,
        );
        let y = rect.bottom() - title.size().y - 20.0;
        ui.painter().galley(pos2(x, y), title, color);
        if let Some(name) = &watch.channel {
            let avatar = Rect::from_min_size(pos2(x, y - 46.0), vec2(34.0, 34.0));
            yt_feed::avatar(ui, avatar, name, &watch.avatar);
            if let Some(id) = &watch.channel_id
                && widgets::named(
                    ui.interact(
                        avatar.with_max_x(x + width),
                        ui.scope_id().with("short-creator"),
                        Sense::click(),
                    ),
                    name,
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(name)
                .clicked()
            {
                channel = Some(id.clone());
            }
            widgets::text_at_elided(
                ui,
                pos2(x + 44.0, y - 37.0),
                name,
                theme::semibold(14.0),
                color,
                (width - 44.0).max(1.0),
            );
        }
        let url = format!("https://www.youtube.com/shorts/{}", watch.video_id);
        let p = pos2(rect.right() + 36.0, rect.bottom() - 62.0);
        let comments = p - vec2(0.0, 80.0);
        let spacing = ((rect.height() - 100.0) / 3.0).clamp(62.0, 80.0);
        for (index, (rating, label, glyph)) in yt_player::ratings().into_iter().enumerate() {
            let center = comments - vec2(0.0, spacing * (2 - index) as f32);
            if round(ui, center, label, glyph).clicked() {
                rating_click = Some(rating);
            }
            if watch.rating == Some(rating) {
                ui.painter()
                    .circle_stroke(center, 24.0, (2.0, theme::text()));
            }
            ui.painter().text(
                center + vec2(0.0, 26.0),
                Align2::CENTER_TOP,
                label,
                theme::semibold(11.0),
                theme::text(),
            );
        }
        if round(
            ui,
            comments,
            crate::tr!("player-comments"),
            icon::ELLIPSIS_VERTICAL,
        )
        .clicked()
        {
            app.yt_comments.open = !app.yt_comments.open;
        }
        ui.painter().text(
            comments + vec2(0.0, 29.0),
            Align2::CENTER_TOP,
            crate::tr!("player-comments"),
            theme::semibold(11.0),
            theme::text(),
        );
        let share = round(ui, p, crate::tr!("ui-share"), icon::LINK);
        ui.painter().text(
            p + vec2(0.0, 29.0),
            Align2::CENTER_TOP,
            crate::tr!("ui-share"),
            theme::semibold(12.0),
            theme::text(),
        );
        widgets::menu_popup(&share).show(|ui| {
            widgets::menu_body(ui, 216.0);
            if widgets::menu_action(ui, Some(icon::COPY), crate::tr!("ui-copy-link")) {
                ui.ctx().copy_text(url.clone());
                app.toast(crate::tr!("status-link-copied"));
            }
            yt_feed::share_options(ui, &url);
        });
    }
    if let Some(choice) = rating_click {
        app.yt_rate(ui.ctx(), choice);
    }
    if let Some(id) = channel {
        app.yt_visit(Route::Browse(crate::yt::Section::Channel(id)));
    } else if let Some(next) = step {
        app.yt_reel_step(ui.ctx(), next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_step_per_touchpad_gesture() {
        let mut reel = Reel::default();
        reel.accumulate(0.0, -18.0);
        assert!(reel.pending.is_none());
        reel.accumulate(0.01, -21.0);
        assert_eq!(reel.pending.take(), Some(true));
        reel.accumulate(0.12, -48.0);
        assert!(reel.pending.is_none());
        reel.accumulate(0.4, 42.0);
        assert_eq!(reel.pending, Some(false));
    }

    #[test]
    fn no_wrap_at_the_ends_or_loss_of_aspect_on_a_narrow_screen() {
        let items = ["a", "b"].map(|id| VideoItem {
            id: id.into(),
            ..Default::default()
        });
        assert_eq!(neighbor(&items, "a", false), None);
        assert_eq!(neighbor(&items, "a", true), Some(1));
        assert_eq!(neighbor(&items, "b", true), None);
        for width in [280.0, 1080.0, 1839.0] {
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 891.0));
            let rect = frame_rect(screen);
            assert!(screen.contains_rect(rect));
            assert!((rect.aspect_ratio() - 9.0 / 16.0).abs() < 0.001);
            assert!(rect.right() + 60.0 <= screen.right());
        }
    }
}
