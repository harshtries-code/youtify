//! The service switcher belongs to the window. Its geometry must not depend
//! on the active theme, logo width, search field or web toolbar.
use super::{App, dev, titlebar, widgets};
use crate::{
    service::Service,
    theme::{self, icon},
};
use egui::{Align2, Color32, Rect, Sense, Ui, pos2, vec2};

fn geometry(width: f32, end: f32) -> (f32, [f32; 3]) {
    let start = (width - 480.).clamp(280., 388.);
    let widths = if width >= 1060. && end - start >= 595. {
        [78., 114., 68.]
    } else {
        [34.; 3]
    };
    (start, widths)
}

pub(super) fn anchor(ui: &Ui) -> f32 {
    let screen = ui.ctx().content_rect();
    screen.left() + geometry(screen.width(), ui.max_rect().right() - screen.left()).0
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let screen = ui.ctx().content_rect();
    let (_, widths) = geometry(screen.width(), ui.max_rect().right() - screen.left());
    let left = anchor(ui).max(ui.next_widget_position().x);
    let top = screen.top() + f32::from(titlebar::top_margin(14, 42.)) + 4.;
    let rect = Rect::from_min_size(pos2(left, top), vec2(widths.iter().sum::<f32>() + 10., 34.));
    ui.allocate_space(vec2(
        (rect.right() - ui.next_widget_position().x).max(0.),
        34.,
    ));
    ui.painter().rect_filled(rect, 17, theme::panel(0.82));
    let mut x = left + 3.;
    let mut clicked = None;
    for ((service, width), target) in Service::ALL.into_iter().zip(widths).zip([
        "switch-youtube",
        "switch-music",
        "switch-spotify",
    ]) {
        let area = Rect::from_min_size(pos2(x, top + 3.), vec2(width, 28.));
        x += width + 2.;
        let response = widgets::named(
            ui.interact(area, egui::Id::unique(target), Sense::click()),
            service.label(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
        dev::tour_target(ui, target, area);
        let selected = service == app.service;
        let hover = theme::anim_bool(
            ui.ctx(),
            response.id.with("hover"),
            response.hovered() || response.has_focus(),
            0.12,
        );
        let fill = if selected {
            service.accent()
        } else {
            theme::glass(0.12 * hover)
        };
        ui.painter().rect_filled(area, 14, fill);
        let text = if selected {
            theme::on_fill(fill)
        } else {
            theme::text_dim()
        };
        if response.has_focus() {
            ui.painter()
                .rect_stroke(area, 14, (1., theme::text()), egui::StrokeKind::Inside);
        }
        if width > 34. {
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                service.label(),
                theme::semibold(12.),
                text,
            );
        } else {
            match service {
                Service::YouTube => widgets::play_triangle(ui, area.center(), 5., text),
                Service::YouTubeMusic => {
                    widgets::icon_at(ui, area.center(), icon::MUSIC, 16., text)
                }
                Service::Spotify => spotify_mark(
                    ui,
                    area.center(),
                    text,
                    if selected { fill } else { theme::panel(1.) },
                ),
            }
        }
        if !selected && response.clicked() {
            clicked = Some((service, area.center()));
        }
        if width <= 34. {
            response.on_hover_text(service.label());
        }
    }
    if let Some((service, origin)) = clicked {
        app.transition_to(ui, service, origin);
    }
}

pub(super) fn spotify_mark(ui: &Ui, center: egui::Pos2, face: Color32, ink: Color32) {
    ui.painter().circle_filled(center, 9., face);
    for i in 0..3 {
        let y = -3. + i as f32 * 3.;
        let wide = 5.8 - i as f32 * 0.7;
        ui.painter()
            .add(egui::epaint::QuadraticBezierShape::from_points_stroke(
                [
                    center + vec2(-wide, y),
                    center + vec2(0., y - 1.8),
                    center + vec2(wide, y + 1.),
                ],
                false,
                Color32::TRANSPARENT,
                (1.7 - i as f32 * 0.24, ink),
            ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_window_service_slots_ignore_header_padding() {
        for width in [760., 900., 1059., 1060., 1200., 1536., 1920.] {
            let (start, slots) = geometry(width, width);
            assert_eq!((start, slots), geometry(width, width - 12.));
            assert!(start + slots.iter().sum::<f32>() + 10. <= width - 270.);
        }
    }
}
