//! Service-specific samples use the candidate preset, never mutate the active theme.
use super::App;
use crate::{
    preset::{BgMode, Preset},
    service::Service,
    theme,
};
use egui::{Color32, Rect, Ui, vec2};

pub(super) fn draw(ui: &Ui, app: &App, p: &Preset, img: Rect, hover: f32) {
    let paint = ui.painter();
    let sp = app.service == Service::Spotify;
    let scale = img.width() / 240.;
    let area = |x: f32, y: f32, w: f32, h: f32| {
        Rect::from_min_size(img.min + vec2(x, y) * scale, vec2(w, h) * scale)
    };
    let accent = p.accent(app.service.accent());
    let base = p.solid();
    let Some(d) = p.design else { return };
    let colors = d.colors();
    let ink = colors.text;
    let tint = match p.background.mode {
        BgMode::Solid => 0.,
        BgMode::AccentGradient => 0.18,
        _ => (0.32 * (1. - p.background.page_dim)).clamp(0.07, 0.3),
    };
    let top = theme::lerp_color(base, accent, tint);
    paint.rect_filled(img, 10, base);
    for i in 0..14 {
        let band = area(0., i as f32 * 6., 240., 6.1);
        let r = if i == 0 {
            egui::CornerRadius {
                nw: 10,
                ne: 10,
                sw: 0,
                se: 0,
            }
        } else {
            egui::CornerRadius::ZERO
        };
        paint.rect_filled(band, r, theme::lerp_color(top, base, i as f32 / 14.));
    }
    paint.rect_filled(area(0., 0., 240., 23.), 5, colors.navigation);
    paint.rect_filled(area(0., 21., 49., 129.), 5, colors.navigation);
    let bar = |x, y, w, h, opacity| {
        paint.rect_filled(area(x, y, w, h), 2, theme::with_alpha(ink, opacity))
    };
    paint.rect_filled(
        area(8., 7., 14., 10.),
        if sp { 6. } else { 3. },
        app.service.accent(),
    );
    if !sp {
        paint.add(egui::Shape::convex_polygon(
            [(13., 9.), (13., 15.), (18., 12.)]
                .map(|(x, y)| img.min + vec2(x, y) * scale)
                .to_vec(),
            Color32::WHITE,
            egui::Stroke::NONE,
        ));
    }
    paint.text(
        area(25., 6., 50., 12.).left_center(),
        egui::Align2::LEFT_CENTER,
        app.service.label(),
        theme::bold(8. * scale),
        ink,
    );
    paint.rect_filled(
        area(84., 6., 94., 12.),
        p.app.search_radius * 0.25,
        theme::with_alpha(ink, p.app.search_alpha.max(0.12)),
    );
    paint.circle_filled(area(217., 6., 12., 12.).center(), 5. * scale, accent);
    paint.rect_filled(
        area(6., 26., 40., 12.),
        p.app.card_radius * 0.2,
        theme::with_alpha(ink, 0.14),
    );
    for i in 0..if sp { 2 } else { 7 } {
        let y = 30. + i as f32 * 15.;
        paint.circle_filled(
            area(10., y, 5., 5.).center(),
            2.2 * scale,
            if i == 0 {
                accent
            } else {
                theme::with_alpha(ink, 0.5)
            },
        );
        bar(19., y + 1., if i % 3 == 0 { 19. } else { 24. }, 2.5, 0.6);
    }
    if sp {
        let inset = d.inset * 0.28;
        let radius = p.app.card_radius * 0.25;
        let y_rail = if d.progress == "full width" { 22. } else { 144. };
        paint.rect_filled(area(53., y_rail, 180., 2.), 1., colors.muted);
        paint.rect_filled(area(53., y_rail, 63. + hover * 30., 2.), 1., accent);
        for i in 0..5 {
            let y = 27. + 23. * i as f32;
            let row = area(51. + inset, y - 1., 184. - 2. * inset, 21.);
            let amount = if i == 1 { 1. } else if i == 2 { hover } else { 0. };
            match d.transition {
                "slide" | "wipe" => {
                    paint.rect_filled(row, radius, colors.panel);
                    let width = row.width() * amount;
                    let fill = if d.transition == "slide" {
                        row.with_min_x(row.right() - width)
                    } else {
                        row.with_max_x(row.left() + width)
                    };
                    paint.rect_filled(fill, radius, colors.selected);
                }
                "ruler" => {
                    paint.rect_filled(row, radius, theme::with_alpha(colors.selected, amount));
                    paint.rect_filled(area(51., y, 2., 19. * amount), 1., accent);
                }
                _ => {
                    paint.rect_filled(row, radius, theme::lerp_color(colors.panel, colors.selected, amount));
                    paint.rect_stroke(row, radius, (0.6, colors.muted), egui::StrokeKind::Inside);
                }
            }
            let r = area(54. + inset, y, 19., 19.);
            paint.rect_filled(
                r,
                (p.app.thumb_radius * 0.25).min(5.),
                theme::lerp_color(accent, base, i as f32 * 0.14),
            );
            paint.circle_stroke(r.center(), 5. * scale, (1.3, theme::with_alpha(ink, 0.7)));
            if d.layout == "split console" {
                bar(80., y + 7., 44. + i as f32 * 4., 3.5, 0.82);
                bar(153., y + 7., 40., 2.5, 0.55);
            } else {
                bar(80., y + 4., 70. + i as f32 * 6., 3.5, 0.82);
                bar(80., y + 11., 44., 2.5, 0.5);
            }
            bar(208., y + 7., 16., 2.5, 0.5);
        }
    } else {
        for i in 0..5 {
            paint.rect_filled(
                area(54. + i as f32 * 36., 26., 32., 10.),
                p.app.chip_radius.unwrap_or(8.) * 0.25,
                theme::with_alpha(ink, if i == 0 { 0.85 } else { 0.14 }),
            );
        }
        let inset = d.inset * 0.25;
        for i in 0..6 {
            let x = 54. + (i % 3) as f32 * 60.;
            let t = if i == 0 { hover } else { 0. };
            let lift = if d.transition == "rise" { t * 3. } else { 0. };
            let y = 42. + (i / 3) as f32 * 53. - lift;
            let fill = theme::lerp_color(colors.panel, colors.selected, t);
            paint.rect_filled(area(x - 1., y - 1., 58., 49.), p.app.card_radius * 0.3, fill);
            let r = area(x + inset, y + inset, 56. - 2. * inset, 31.5 - 2. * inset);
            let rad = (p.app.thumb_radius * 0.25).min(8.);
            paint.rect_filled(
                r,
                rad,
                theme::lerp_color(base, accent, 0.27 + (i % 3) as f32 * 0.13),
            );
            paint.circle_filled(r.center(), 5. * scale, theme::with_alpha(base, 0.65));
            let center = r.center();
            paint.add(egui::Shape::convex_polygon(
                [vec2(-1.5, -2.5), vec2(-1.5, 2.5), vec2(2.5, 0.)]
                    .map(|v| center + v * scale).to_vec(), ink, egui::Stroke::NONE,
            ));
            if i == 0 {
                let end = 31. + t * 14.;
                let h = if d.progress == "fine" { 1. } else { 1.8 };
                paint.rect_filled(area(x, y + 30., end, h), 1, accent);
                if d.transition == "underline" {
                    paint.rect_filled(area(x, y + 47., t * 56., 1.), 0, accent);
                }
            }
            paint.circle_filled(
                area(x, y + 35., 7., 7.).center(),
                3.5 * scale,
                theme::with_alpha(ink, 0.48),
            );
            bar(x + 10., y + 35., 43., 3., 0.83);
            bar(x + 10., y + 41., 29., 2.5, 0.44);
        }
    }
    paint.rect_stroke(
        img,
        10,
        (1., theme::with_alpha(ink, 0.14)),
        egui::StrokeKind::Inside,
    );
}
