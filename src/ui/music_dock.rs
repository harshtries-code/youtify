//! The music transport follows the listener into the other services.
//! Its position is independent of the queue and the playback clock.
use super::{App, widgets};
use crate::{
    service::Service,
    theme::{self, icon},
};
use egui::{Color32, Pos2, Rect, Sense, Ui, pos2, vec2};

#[derive(Default)]
pub(super) struct Dock {
    pub amount: f32,
    last: Option<f64>,
    target: Option<Rect>,
    pub enabled: bool,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Dock {
    pub fn tick(
        &mut self,
        now: f64,
        enabled: bool,
        away: bool,
        grain: bool,
        duration: f32,
    ) -> bool {
        let dt = self
            .last
            .replace(now)
            .map_or(0.0, |prev| (now - prev).clamp(0.0, 0.05) as f32);
        self.enabled = enabled;
        if !enabled {
            self.amount = 0.0;
            self.target = None;
            return false;
        }
        let end = if away { 1.0 } else { 0.0 };
        if duration <= 0.0 {
            self.amount = end;
        } else if !grain {
            // Reverse from the current position even on quick repeated switches.
            self.amount += (end - self.amount).clamp(-dt / duration, dt / duration);
        }
        self.amount != end
    }

    /// Space comes out of the search box, never the account or window buttons.
    pub fn reserve(&mut self, right: f32, y: f32, room: f32) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let width = match room {
            n if n >= 218.0 => (n - 14.0).min(304.0),
            n if n >= 116.0 => 102.0,
            n if n >= 84.0 => 70.0,
            _ => 36.0,
        };
        self.target = Some(Rect::from_center_size(
            pos2(right - 0.5 * width, y),
            vec2(width, 42.0),
        ));
        self.return_space(right)
    }

    // The Music header reappears before the pill leaves the old header.
    pub fn return_space(&self, right: f32) -> f32 {
        let width = self
            .target
            .map_or(0.0, |r| (right - r.left() + 14.0).max(0.0));
        width * smooth((self.amount - 0.35) / 0.52)
    }

    pub fn at_bottom(&self) -> bool {
        self.amount <= 0.08
    }

    pub fn bottom_fraction(&self) -> f32 {
        1.0 - smooth((self.amount - 0.12) / 0.42)
    }
}

fn flight(start: Rect, target: Rect, amount: f32) -> Rect {
    let fold = smooth((amount - 0.08) / 0.43);
    let travel = smooth((amount - 0.24) / 0.76);
    let x = smooth((amount - 0.20) / 0.70);
    let size = egui::lerp(start.size()..=target.size(), fold);
    let center = pos2(
        egui::lerp(start.center().x..=target.center().x, x),
        egui::lerp(start.center().y..=target.center().y, travel),
    );
    Rect::from_center_size(center, size)
}

fn button(ui: &Ui, at: Pos2, icon: char, label: &str, primary: bool, fold: f32) -> bool {
    let area = Rect::from_center_size(at, vec2(30.0, 32.0));
    if primary {
        super::dev::tour_target(ui, "music-toggle", area);
    }
    let resp = widgets::named(
        ui.interact(area, ui.scope_id().with(icon), Sense::click()),
        label,
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(label);
    let hover = theme::anim_bool(
        ui.ctx(),
        resp.id.with("over"),
        resp.hovered() || resp.has_focus(),
        0.14,
    );
    if primary {
        ui.painter()
            .circle_filled(at, egui::lerp(23.0..=13.0, fold) + hover, theme::text());
        let fg = theme::on_fill(theme::text());
        let size = egui::lerp(8.0..=5.5, fold);
        if icon == icon::PLAY {
            widgets::play_triangle(ui, at, size, fg);
        } else {
            widgets::pause_bars(ui, at, size, fg);
        }
    } else {
        ui.painter()
            .circle_filled(at, 14.0, theme::glass(hover * 0.14));
        widgets::icon_at(ui, at, icon, 15.0, theme::text());
    }
    resp.clicked()
}

pub(super) fn show(app: &mut App, root: &mut Ui, screen: Rect) {
    let amount = app.music_dock.amount;
    let Some(target) = app.music_dock.target else {
        return;
    };
    if app.music_dock.at_bottom()
        || app.fullscreen
        || app.np_open
        || app.yt_active()
        || app.resume_at.is_some()
    {
        return;
    }
    let Some(track) = app.current() else { return };
    let start = screen.with_min_y(screen.bottom() - app.bar_height());
    let r = flight(start, target, amount);
    let mut child = root.new_child(egui::UiBuilder::new().id_salt("music-dock").max_rect(r));
    child.set_clip_rect(screen);
    let ui = &child;
    let radius = r.height() * 0.5 * smooth(amount / 0.32);
    let bg = if let Some(design) = crate::preset::active().design {
        design.colors().panel
    } else if theme::light() {
        Color32::from_gray(241)
    } else {
        Color32::from_gray(34)
    };
    if amount < 1.0 {
        ui.painter().rect_filled(
            r.translate(vec2(0.0, 4.0)).expand(3.0),
            radius + 3.0,
            Color32::from_black_alpha(36),
        );
    }
    ui.painter().rect_filled(r, radius, bg);
    ui.painter().rect_stroke(
        r,
        radius,
        (1.0, theme::glass(0.13)),
        egui::StrokeKind::Inside,
    );
    let y = r.center().y;
    let full = r.width() >= 200.0;
    let fold = smooth((amount - 0.11) / 0.35);
    let step = egui::lerp(64.0..=31.0, fold);
    let center = if full {
        egui::lerp(r.center().x..=r.right() - 52.0, fold)
    } else {
        r.right() - if r.width() >= 100.0 { 50.0 } else { 18.0 }
    };
    let mut open = false;
    let mut seek = None;
    let elapsed = app.audio.status.position_smooth().as_secs_f32();
    let duration = app
        .audio
        .status
        .duration()
        .map(|d| d.as_secs_f32())
        .filter(|d| *d > 0.0)
        .or_else(|| track.duration.map(|d| d as f32).filter(|d| *d > 0.0))
        .filter(|_| !super::dev::isolated_fixture("YTM_TEST_NO_DURATION"));
    let clock = duration.map_or_else(
        || super::fmt_time(elapsed as u32),
        |total| super::fmt_running(elapsed, total, false),
    );
    if !full
        && amount == 1.0
        && let Some(total) = duration
    {
        let points = (0..=40)
            .map(|i| {
                let angle = std::f32::consts::TAU
                    * (i as f32 / 40.0 * (elapsed / total).clamp(0., 1.) - 0.25);
                pos2(center + angle.cos() * 15., y + angle.sin() * 15.)
            })
            .collect();
        ui.painter().add(egui::Shape::line(
            points,
            egui::Stroke::new(2., Service::YouTubeMusic.accent()),
        ));
    }
    if r.width() >= 68.0 {
        let side = (r.height() - 10.0).clamp(26.0, 60.0);
        let cover = Rect::from_center_size(
            pos2(r.left() + egui::lerp(16.0..=5.0, fold) + side * 0.5, y),
            vec2(side, side),
        );
        widgets::paint_cover(
            ui,
            cover,
            &track.thumbs,
            egui::lerp(12.0..=side * 0.5, fold),
            1.0,
        );
        // A Music badge stays visible even in the compact transport. The
        // surrounding tab owns the panel, but it does not own the stream.
        let badge = cover.right_bottom() - vec2(4., 4.);
        ui.painter().circle_filled(badge, 7., bg);
        ui.painter().circle_filled(badge, 6., Service::YouTubeMusic.accent());
        ui.painter().circle_stroke(badge, 4., (0.8, Color32::WHITE));
        widgets::play_triangle(ui, badge, 2., Color32::WHITE);
        let text_x = cover.right() + 8.0;
        let end = center - if full { step + 18.0 } else { 15.0 };
        let progress = crate::preset::active().design.map(|d| d.progress);
        let top = full && duration.is_some() && progress == Some("full width");
        let title = Rect::from_min_max(r.min, pos2(end, r.bottom()));
        let title = if top { title.with_min_y(y - 13.) } else { title.with_max_y(y + 6.) };
        if full {
            let width = (end - text_x).max(1.0);
            widgets::text_at(
                ui,
                pos2(text_x, y - if top { 12. } else { 19. }),
                &track.title,
                theme::semibold(12.0),
                theme::text(),
                width,
            );
            widgets::text_at(
                ui,
                pos2(text_x, y + if top { 2. } else { -5. }),
                &clock,
                theme::regular(10.5),
                theme::text_dim(),
                width,
            );
            if let Some(total) = duration {
                let mut fraction = (elapsed / total).clamp(0., 1.);
                let rail = if top {
                    Rect::from_center_size(pos2(r.center().x, y - 20.), vec2(r.width() - 40., 4.))
                } else {
                    Rect::from_center_size(pos2(text_x + width * 0.5, y + 14.), vec2(width, 4.))
                };
                let mut highlight = false;
                if amount == 1.0 {
                    let hit = widgets::named(
                        ui.interact(
                            rail.expand2(vec2(2., 5.)),
                            ui.scope_id().with("seek"),
                            Sense::click_and_drag(),
                        ),
                        crate::tr!("ui-seek"),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                    super::dev::tour_target(ui, "music-seek", hit.rect);
                    if hit.drag_started() || hit.clicked() {
                        hit.request_focus();
                    }
                    highlight = hit.hovered() || hit.dragged() || hit.has_focus();
                    let pointer = hit.interact_pointer_pos().or_else(|| hit.hover_pos());
                    if let Some(pos) = pointer {
                        let preview = seek_fraction(pos.x, rail.left(), rail.width());
                        if hit.dragged()
                            || hit.drag_stopped()
                            || hit.clicked_by(egui::PointerButton::Primary)
                        {
                            fraction = preview;
                            if !hit.dragged() {
                                seek = Some(std::time::Duration::from_secs_f32(total * preview));
                            }
                        }
                        // The top rail is above the artwork and clock. Clear both.
                        egui::Tooltip::for_enabled(&hit)
                            .at_pointer()
                            .gap(if top { 46. } else { 12. })
                            .show(|ui| {
                                ui.label(super::fmt_time((preview * total) as u32));
                            });
                    }
                    if hit.has_focus() {
                        use egui::Key;
                        ui.memory_mut(|memory| {
                            memory.set_focus_lock_filter(hit.id, egui::EventFilter {
                                horizontal_arrows: true,
                                ..Default::default()
                            });
                        });
                        let at = ui.input_mut(|input| {
                            [
                                (Key::Home, 0.),
                                (Key::End, total),
                                (Key::ArrowLeft, elapsed - 5.),
                                (Key::ArrowRight, elapsed + 5.),
                            ]
                            .into_iter()
                            .find(|(key, _)| input.consume_key(egui::Modifiers::NONE, *key))
                        });
                        if let Some((_, seconds)) = at {
                            seek =
                                Some(std::time::Duration::from_secs_f32(seconds.clamp(0., total)));
                        }
                    }
                    widgets::focus_ring(ui, &hit, rail.expand(2.), 4.);
                }
                let line = if highlight {
                    rail.expand2(vec2(0., 2.))
                } else {
                    rail
                };
                let x = line.left() + fraction * line.width();
                let rounding = if progress == Some("square") { 0 } else { 3 };
                ui.painter().rect_filled(line, rounding, theme::glass(0.22));
                ui.painter()
                    .rect_filled(line.with_max_x(x), rounding, Service::YouTubeMusic.accent());
                if highlight {
                    ui.painter()
                        .circle_filled(pos2(x, line.center().y), 4., theme::text());
                }
            }
        }
        open = widgets::named(
            ui.interact(
                title,
                ui.scope_id().with("music"),
                Sense::click(),
            ),
            Service::YouTubeMusic.label(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "{} · {}\n{} · {}",
            Service::YouTubeMusic.label(),
            clock,
            track.title,
            track.artist_line()
        ))
        .clicked();
    }
    let (glyph, label) = if app.playing() || app.buffering {
        (icon::PAUSE, crate::tr!("ui-pause"))
    } else {
        (icon::PLAY, crate::tr!("ui-play"))
    };
    if button(ui, pos2(center, y), glyph, label, true, fold) {
        app.toggle();
    }
    if full
        && button(
            ui,
            pos2(center - step, y),
            icon::SKIP_BACK,
            crate::tr!("ui-previous"),
            false,
            fold,
        )
    {
        app.prev();
    }
    if r.width() >= 100.0
        && button(
            ui,
            pos2(center + step, y),
            icon::SKIP_FORWARD,
            crate::tr!("ui-next"),
            false,
            fold,
        )
    {
        app.next();
    }
    if let Some(at) = seek {
        app.seek_to(at);
    }
    if open {
        app.transition_to(ui, Service::YouTubeMusic, target.center());
    }
}

fn seek_fraction(x: f32, left: f32, width: f32) -> f32 {
    ((x - left) / width.max(1.0)).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_seek_reaches_both_ends_and_clamps_outside_drag() {
        assert_eq!(seek_fraction(4., 10., 40.), 0.);
        assert_eq!(seek_fraction(30., 10., 40.), 0.5);
        assert_eq!(seek_fraction(70., 10., 40.), 1.);
    }

    #[test]
    fn waits_for_grain_and_reverses_without_jumping() {
        let mut d = Dock::default();
        d.tick(0.0, true, false, false, 0.7);
        d.tick(0.9, true, true, true, 0.7);
        assert_eq!(d.amount, 0.0);
        d.tick(1.0, true, true, false, 0.7);
        let midway = d.amount;
        assert!(midway > 0.0 && midway < 1.0);
        d.tick(1.01, true, false, false, 0.7);
        assert!(d.amount < midway && d.amount > 0.0);
        assert!(!d.tick(1.02, true, true, false, 0.0));
        assert_eq!(d.amount, 1.0);
        d.tick(1.03, false, true, false, 0.7);
        assert_eq!(d.amount, 0.0);
    }

    #[test]
    fn path_stays_in_the_window_and_ends_in_the_header() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1366.0, 768.0));
        let start = window.with_min_y(686.0);
        let mut d = Dock {
            enabled: true,
            amount: 1.0,
            ..Default::default()
        };
        for room in [55.0, 88.0, 116.0, 220.0, 410.0] {
            assert!(d.reserve(1100.0, 28.0, room) <= room);
            let target = d.target.unwrap();
            assert_eq!(1200.0 - d.return_space(1200.0), target.left() - 14.0);
            assert_eq!(flight(start, target, 0.0), start);
            assert_eq!(flight(start, target, 1.0), target);
            for n in 0..=100 {
                assert!(window.contains_rect(flight(start, target, n as f32 / 100.0)));
            }
        }
    }
}
