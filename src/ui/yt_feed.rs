//! Video cards, ordered shelves and one cancellable inline decoder.
use super::{App, widgets};
use crate::{
    theme::{self, icon},
    yt::{Slot, VideoItem},
};
use egui::{Align2, Color32, Rect, Sense, Ui, pos2, vec2};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

const DWELL: f64 = 0.48;
fn gap() -> f32 { crate::preset::active().design.map_or(16., |d| d.gap) }

#[derive(Default)]
struct Dwell {
    candidate: Option<String>,
    since: f64,
    requested: bool,
}

impl Dwell {
    fn id(&self) -> Option<&str> {
        self.candidate.as_deref()
    }

    fn update(&mut self, item: Option<&str>, now: f64) -> bool {
        if self.id() != item {
            self.candidate = item.map(str::to_owned);
            self.since = now;
            self.requested = false;
        }
        if item.is_some() && !self.requested && now - self.since >= DWELL {
            self.requested = true;
            return true;
        }
        false
    }
}

fn seconds(time: &str) -> Option<f32> {
    let mut parts = time.trim().split(':');
    let first: u32 = parts.next()?.parse().ok()?;
    let mut total = first;
    let mut count = 1;
    for number in parts {
        let n: u32 = number.parse().ok()?;
        if n >= 60 || count == 3 {
            return None;
        }
        total = total.checked_mul(60)?.checked_add(n)?;
        count += 1;
    }
    (count > 1 && total > 0).then_some(total as f32)
}

fn row_layout(width: f32, shorts: bool) -> (usize, f32) {
    // Keep three cards beside the sidebar at the default window size and
    // 528-point thumbnails at 1616. Add more only on wider monitors.
    let gap = gap();
    let (minimum, target, wide) = if shorts { (192., 5, 286.) } else { (278., 3, 414.) };
    let fits = |min: f32| ((width + gap) / (min + gap)).floor() as usize;
    let count = fits(minimum).clamp(1, target).max(fits(wide));
    (count, (width + gap) / count as f32 - gap)
}

#[derive(Default)]
pub(super) struct Preview {
    dwell: Dwell,
    player: Option<crate::video::Player>,
    clock: Arc<crate::audio::AudioStatus>,
    frame: Option<egui::TextureHandle>,
    last_time: Option<f64>,
    position: f64,
}

impl Preview {
    pub(super) fn attach(
        &mut self,
        id: &str,
        stream: crate::innertube::VideoStream,
        http: reqwest::Client,
    ) {
        if self.dwell.id() == Some(id) {
            self.player = Some(crate::video::Player::start(
                stream,
                http,
                self.clock.clone(),
            ));
        }
    }

    fn tick(&mut self, ui: &Ui, now: f64) {
        let Some(player) = &self.player else { return };
        if player.failed() {
            self.player = None;
            self.frame = None;
            return;
        }
        if let Some(last) = self.last_time.replace(now) {
            self.position += (now - last).clamp(0.0, 0.1);
        }
        self.clock
            .position_ms
            .store((self.position * 1000.0) as u64, Ordering::Relaxed);
        if let Some(frame) = player.take_due() {
            match self.frame.as_mut() {
                Some(texture) if texture.size() == frame.image.size => {
                    texture.set_partial([0, 0], frame.image, egui::TextureOptions::LINEAR);
                }
                _ => {
                    log::debug!("YouTube inline first frame");
                    self.frame = Some(ui.ctx().load_texture(
                        "yt-preview",
                        frame.image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
        }
        super::pace::repaint_after(ui.ctx(), Duration::from_millis(16));
    }
}

impl App {
    pub(super) fn yt_hover(&mut self, ui: &Ui, id: Option<&str>) {
        let now = ui.input(|i| i.time);
        let eligible = self.yt_preferences.previews
            && (!self.yt_active() || self.yt_controls.paused)
            && ui.input(|i| {
                (i.focused || super::dev_var("YTM_SCRIPT").is_some())
                    && i.smooth_scroll_delta == egui::Vec2::ZERO
            })
            && !self.settings_open
            && !self.search_focused
            && !egui::Popup::is_any_open(ui.ctx());
        let id = id.filter(|_| eligible);
        if self.yt_preview.dwell.id() != id {
            self.yt_requests.cancel_slot(Slot::Preview);
            self.yt_preview = Preview::default();
        }
        let preview = &mut self.yt_preview;
        if preview.dwell.update(id, now)
            && let Some(id) = id
        {
            let t =
                self.yt_requests
                    .start(Slot::Preview, self.service_gen, self.backend.api().epoch());
            let handle = self.backend
                .request_youtube(crate::backend::Req::YtVideoStream(id.to_owned(), 360), t);
            self.yt_requests.attach(t, handle);
        } else if id.is_some() && !preview.dwell.requested {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(
                (preview.dwell.since + DWELL - now).max(0.0),
            ));
        }
        preview.tick(ui, now);
    }
}

#[derive(Default)]
struct Input {
    hovered: Option<String>,
    open: Option<(String, bool)>,
    channel: Option<String>,
    copied: bool,
    chapter: Option<(String, u32)>,
}

pub(super) fn thumbnail(ui: &Ui, it: &VideoItem, rect: Rect) {
    ui.painter().rect_filled(rect, 12, theme::glass(0.07));
    if let Some(thumb) = crate::model::pick_thumb(
        &it.thumbs,
        (rect.width() * ui.ctx().pixels_per_point()) as u32,
    ) {
        let aspect = if thumb.height > 0 {
            thumb.width as f32 / thumb.height as f32
        } else {
            16.0 / 9.0
        };
        let crop = rect.aspect_ratio() / aspect;
        let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(crop.min(1.0), (1.0 / crop).min(1.0)));
        widgets::paint_remote(ui, &thumb.url, rect, crate::preset::active().app.thumb_radius, uv, Color32::WHITE);
    }
    if !it.short
        && let Some(d) = &it.duration
    {
        super::pages::yt_duration_badge(ui, rect, d);
    }
    if let Some(pct) = it.progress {
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 1.5,
            (3.0, Color32::from_gray(90)),
        );
        ui.painter().hline(
            rect.left()..=rect.left() + rect.width() * f32::from(pct) / 100.0,
            rect.bottom() - 1.5,
            (3.0, Color32::from_rgb(255, 0, 51)),
        );
    }
}

pub(super) fn avatar(ui: &Ui, r: Rect, name: &str, thumbs: &[crate::model::Thumb]) {
    let radius = r.width() * 0.5;
    ui.painter()
        .circle_filled(r.center(), radius, theme::glass(0.17));
    if let Some(t) = crate::model::pick_thumb(thumbs, 64) {
        widgets::paint_remote(ui, &t.url, r, radius, t.square_uv(), Color32::WHITE);
    } else if let Some(first) = name.chars().next() {
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            first.to_uppercase().to_string(),
            theme::semibold(radius * 0.88),
            theme::text(),
        );
    }
}

pub(super) fn share_options(ui: &mut Ui, url: &str) {
    if widgets::menu_action(ui, Some(icon::MAXIMIZE_2), crate::tr!("yt-open-site")) {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
    if widgets::menu_action(ui, Some(icon::USERS), crate::tr!("yt-share-help")) {
        ui.ctx().open_url(egui::OpenUrl::new_tab(
            "https://support.google.com/youtube/answer/16650958",
        ));
    }
}

fn card_menu(ui: &mut Ui, it: &VideoItem, input: &mut Input) {
    widgets::menu_body(ui, 212.0);
    let url = if it.short {
        format!("https://www.youtube.com/shorts/{}", it.id)
    } else {
        format!("https://www.youtube.com/watch?v={}", it.id)
    };
    if let (Some(channel), Some(name)) = (&it.channel_id, &it.channel)
        && widgets::menu_action(ui, Some(icon::CIRCLE_USER), name)
    {
        input.channel = Some(channel.clone());
    }
    if widgets::menu_action(ui, Some(icon::LINK), crate::tr!("ui-copy-link")) {
        ui.ctx().copy_text(url.clone());
        input.copied = true;
    }
    if widgets::menu_action(ui, Some(icon::MAXIMIZE_2), crate::tr!("yt-open-site")) {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
}

fn card(
    ui: &mut Ui,
    it: &VideoItem,
    rect: Rect,
    row: bool,
    preview: &mut Preview,
    input: &mut Input,
) {
    let timed = super::perf::mark();
    card_body(ui, it, rect, row, preview, input);
    super::perf::add(super::perf::Bucket::Card, timed);
}

fn card_body(
    ui: &mut Ui,
    it: &VideoItem,
    rect: Rect,
    row: bool,
    preview: &mut Preview,
    input: &mut Input,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let id = ui.scope_id().with(("yt-card", &it.id));
    let image_w = if row {
        (rect.width() * 0.40).min(500.0)
    } else {
        rect.width()
    };
    let image_h = if it.short {
        image_w * 1.5
    } else {
        image_w * 9.0 / 16.0
    };
    let image = Rect::from_min_size(rect.min, vec2(image_w, image_h));
    let mouse = ui.input(|i| i.pointer.hover_pos());
    let inside = mouse.is_some_and(|p| rect.contains(p) && ui.clip_rect().contains(p));
    let design = crate::preset::active().design;
    let tint = theme::anim_bool(ui.ctx(), id.with("tint"), inside, design.map_or(0.18, |d| d.seconds));
    if let Some(d) = design {
        let c = d.colors();
        let pad = (d.inset * 0.5).min(d.gap * 0.45);
        let surround = rect.expand(pad);
        let radius = crate::preset::active().app.card_radius;
        match d.transition {
            "underline" => {
                ui.painter().rect_filled(surround.with_min_y(surround.bottom() - 2.0), 0,
                    theme::lerp_color(c.panel, c.accent, tint));
            }
            "curtain" => {
                ui.painter().rect_filled(surround, radius, c.panel);
                ui.painter().rect_filled(surround.with_max_y(surround.top() + surround.height() * tint), radius, c.selected);
            }
            "rise" => {
                ui.painter().rect_filled(surround.translate(vec2(0., -3. * tint)), radius,
                    theme::lerp_color(c.panel, c.selected, tint));
            }
            "crossfade" => {
                ui.painter().rect_filled(surround, radius, theme::lerp_color(c.panel, c.selected, tint));
            }
            _ => {
                ui.painter().rect_filled(surround, radius, theme::with_alpha(c.selected, tint));
            }
        }
    } else if tint > 0.0 {
        ui.painter().rect_filled(rect.expand(7.0), 15, theme::glass(0.075 * tint));
    }
    let x = if row {
        image.right() + gap()
    } else {
        rect.left()
    };
    let y = if row {
        rect.top() + 2.0
    } else {
        image.bottom() + 10.0
    };
    let menu_rect = Rect::from_min_size(pos2(rect.right() - 30.0, y - 4.0), vec2(32.0, 32.0));
    let menu = widgets::named(
        ui.interact(menu_rect, id.with("more"), Sense::click()),
        crate::tr!("ui-more-options"),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand);
    if menu.hovered() {
        ui.painter()
            .circle_filled(menu_rect.center(), 16.0, theme::glass(0.14));
    }
    widgets::icon_at(
        ui,
        menu_rect.center(),
        icon::ELLIPSIS_VERTICAL,
        18.0,
        theme::text(),
    );
    widgets::menu_popup(&menu).show(|ui| card_menu(ui, it, input));

    let title_x = if !row && !it.short && it.channel.is_some() {
        x + 46.0
    } else {
        x
    };
    let title = widgets::galley_wrapped(
        ui,
        &it.title,
        if row {
            theme::regular(18.0)
        } else {
            theme::semibold(16.0)
        },
        theme::text(),
        menu_rect.left() - title_x - 6.0,
        2,
    );
    let title_rect = Rect::from_min_size(pos2(title_x, y), title.size());
    ui.painter().galley(title_rect.min, title, theme::text());
    let title_click = widgets::named(
        ui.interact(title_rect, id.with("title"), Sense::click()),
        &it.title,
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand);
    let meta = [it.views.as_deref(), it.published.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" • ");
    let metadata_y = title_rect.bottom() + 4.0;
    let width = rect.right() - title_x;
    let muted = theme::text_dim();
    if !it.short
        && let Some(channel) = it.channel.as_deref()
    {
        let (side, top) = if row {
            (24.0, metadata_y + 27.0)
        } else {
            (36.0, y)
        };
        let avatar_rect = Rect::from_min_size(pos2(x, top), vec2(side, side));
        avatar(ui, avatar_rect, channel, &it.avatar);
        let pos = if row {
            pos2(x + 32.0, top + 4.0)
        } else {
            pos2(title_x, metadata_y)
        };
        let (name_rect, _) = widgets::text_at_elided(
            ui,
            pos,
            channel,
            theme::regular(13.0),
            muted,
            (rect.right() - pos.x).min(340.0),
        );
        if let Some(channel_id) = &it.channel_id {
            for (area, part) in [(name_rect, "byline"), (avatar_rect, "avatar")] {
                let target =
                    widgets::named(ui.interact(area, id.with(part), Sense::click()), channel)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(channel);
                if target.clicked() {
                    input.channel = Some(channel_id.clone());
                }
            }
        }
    }
    let byline = if !row && it.channel.is_some() && !it.short {
        18.0
    } else {
        0.0
    };
    widgets::text_at_elided(
        ui,
        pos2(title_x, metadata_y + byline),
        &meta,
        theme::regular(13.0),
        muted,
        width,
    );
    if row
        && let Some(summary) = &it.summary
        && rect.height() > 158.0
    {
        let g = widgets::galley_wrapped(ui, summary, theme::regular(12.5), muted, width, 2);
        ui.painter().galley(pos2(x, metadata_y + 68.0), g, muted);
    }
    if row && !it.chapters.is_empty() && rect.bottom() - metadata_y > 121.0 {
        let strip = Rect::from_min_size(pos2(x, metadata_y + 100.0), vec2(width, 36.0));
        let name = crate::tr!("yt-chapters", count = it.chapters.len() as i64);
        let response = widgets::named(
            ui.interact(strip, id.with("chapters"), Sense::click()),
            &name,
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(
            strip,
            8,
            theme::glass(if response.hovered() { 0.17 } else { 0.10 }),
        );
        let mut left = x + 10.0;
        if let Some(thumb) = crate::model::pick_thumb(&it.chapters[0].thumbs, 96) {
            let img = Rect::from_min_size(pos2(left, strip.top() + 4.0), vec2(50.0, 28.0));
            widgets::paint_remote(
                ui,
                &thumb.url,
                img,
                4.0,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            left += 59.0;
        }
        let titles = it
            .chapters
            .iter()
            .take(5)
            .map(|ch| ch.title.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        widgets::text_at_elided(
            ui,
            pos2(left, strip.top() + 10.0),
            &format!("{name}  {titles}"),
            theme::semibold(12.0),
            theme::text(),
            strip.right() - left - 36.0,
        );
        widgets::icon_at(
            ui,
            strip.right_center() - vec2(16.0, 0.0),
            icon::CHEVRON_DOWN,
            17.0,
            theme::text(),
        );
        widgets::menu_popup(&response).show(|ui| {
            widgets::menu_body(ui, width.min(460.0));
            egui::ScrollArea::vertical()
                .max_height(290.0)
                .show(ui, |ui| {
                    for chapter in &it.chapters {
                        let label = format!(
                            "{}    {}",
                            super::yt_player::fmt_time(chapter.start),
                            chapter.title
                        );
                        if widgets::menu_plain(ui, &label) {
                            input.chapter = Some((it.id.clone(), chapter.start));
                            ui.close();
                        }
                    }
                });
        });
    }
    let playing = preview.dwell.id() == Some(&it.id) && preview.frame.is_some();
    let mut hit = image;
    if playing {
        hit.max.y -= 16.0;
    }
    let target = widgets::named(
        ui.interact(hit, id.with("image"), Sense::click()),
        &it.title,
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand);
    if !it.short && mouse.is_some_and(|p| image.contains(p)) && inside {
        input.hovered = Some(it.id.clone());
    }
    if playing && let Some(frame) = &preview.frame {
        egui::Image::new(frame)
            .corner_radius(12)
            .paint_at(ui, image);
        super::shell::smooth_vgradient(
            ui.painter(),
            image.with_min_y(image.bottom() - 50.0),
            Color32::TRANSPARENT,
            Color32::from_black_alpha(170),
        );
        let mut time = super::yt_player::fmt_time(preview.position as u32);
        if let Some(d) = it.duration.as_deref().and_then(seconds) {
            let seek = image
                .shrink2(vec2(9.0, 0.0))
                .with_min_y(image.bottom() - 16.0);
            let response = ui
                .interact(seek, id.with("scrub"), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if (response.clicked() || response.dragged())
                && let Some(p) = response.interact_pointer_pos()
            {
                preview.position =
                    f64::from(d * ((p.x - seek.left()) / seek.width()).clamp(0.0, 1.0));
            }
            let end = seek.left() + seek.width() * (preview.position as f32 / d).clamp(0.0, 1.0);
            ui.painter().hline(
                seek.x_range(),
                seek.center().y,
                (3.0, Color32::from_white_alpha(120)),
            );
            ui.painter().hline(
                seek.left()..=end,
                seek.center().y,
                (3.0, Color32::from_rgb(255, 0, 51)),
            );
            time.push_str(&format!(" / {}", super::yt_player::fmt_time(d as u32)));
        }
        ui.painter().text(
            image.left_bottom() + vec2(12.0, -17.0),
            Align2::LEFT_BOTTOM,
            time,
            theme::semibold(12.0),
            Color32::WHITE,
        );
    } else {
        thumbnail(ui, it, image);
    }
    if target.clicked() || title_click.clicked() {
        input.open = Some((it.id.clone(), it.short));
    }
    let area = target | title_click;
    widgets::right_click_menu(&area).show(|ui| card_menu(ui, it, input));
}

pub(super) fn shorts_mark(ui: &Ui, center: egui::Pos2, color: Color32, cutout: Color32) {
    for dy in [-4.3, 4.3] {
        let p = center + vec2(0.0, dy);
        let a = p + vec2(-4.0, 2.0);
        let b = p + vec2(4.0, -2.0);
        ui.painter().line_segment([a, b], (8.6, color));
        for end in [a, b] {
            ui.painter().circle_filled(end, 4.3, color);
        }
    }
    widgets::play_triangle(ui, center, 3.4, cutout);
}

pub(super) fn chip(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let (fill, fg) = if selected {
        let fill = crate::preset::active().design.map_or_else(theme::text, |d| d.colors().accent);
        (fill, theme::on_fill(fill))
    } else {
        (theme::glass(0.10), theme::text())
    };
    ui.add(
        egui::Button::new(
            egui::RichText::new(label)
                .font(theme::semibold(13.0))
                .color(fg),
        )
        .fill(fill)
        .min_size(vec2(40.0, 32.0))
        .corner_radius(crate::preset::active().app.chip_radius.unwrap_or(8.)),
    )
}

pub(super) fn topics(app: &mut App, ui: &mut Ui) -> bool {
    if app.yt_topics.is_empty() {
        if app.yt_home.is_none() {
            // Hold the chip row's place so the grid doesn't drop on first load.
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.set_height(34.0);
                for width in [42.0, 92.0, 76.0, 66.0, 84.0, 106.0, 70.0, 92.0] {
                    if ui.available_width() < width {
                        break;
                    }
                    let (rect, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
                    ui.painter().rect_filled(rect, 8, theme::glass(0.08));
                }
            });
        }
        return false;
    }
    let mut changed = false;
    ui.add_space(5.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        let discover = app.yt_home.as_ref().is_some_and(|f| f.discover);
        let buttons = if discover { 3. } else { 2. };
        let room = (ui.available_width() - buttons * (36. + ui.spacing().item_spacing.x) - 26.).max(82.);
        let key = ui.scope_id().with("home-topic-offset");
        let offset = ui.ctx().data_mut(|d| d.remove_temp::<f32>(key));
        let (x, max) = ui
            .allocate_ui(vec2(room, 34.0), |ui| {
                let mut scroll = egui::ScrollArea::horizontal()
                    .id_salt("home-topics")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .max_width(room)
                    .auto_shrink([false, true]);
                if let Some(x) = offset {
                    scroll = scroll.horizontal_scroll_offset(x);
                }
                let out = scroll.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 11.0;
                        let all = chip(ui, crate::tr!("yt-all"), app.yt_topic.is_none());
                        if all.clicked() {
                            app.yt_topic = None;
                            changed = true;
                        }
                        for (label, target) in &app.yt_topics {
                            let active = app.yt_topic.as_ref() == Some(target);
                            let button = chip(ui, label, active);
                            if button.clicked() && !active {
                                button.scroll_to_me(None);
                                app.yt_topic = Some(target.clone());
                                changed = true;
                            }
                            if matches!(target, crate::yt::topics::Topic::Public(_)) {
                                button.on_hover_text(crate::tr!("yt-topic-public"));
                            }
                        }
                    });
                });
                (
                    out.state.clamped_offset().x,
                    (out.content_size.x - out.inner_rect.width()).max(0.0),
                )
            })
            .inner;
        ui.spacing_mut().button_padding.x = 6.;
        if discover {
            let refresh = ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(icon::SHUFFLE).font(theme::icon_font(16.0)),
                    )
                    .min_size(vec2(32.0, 32.0))
                    .corner_radius(16),
                )
                .on_hover_text(crate::tr!("yt-public-mix"));
            if widgets::named(refresh, crate::tr!("yt-shuffle")).clicked() {
                changed = true;
            }
        }
        if max > 1.0 {
            for (dir, label, glyph, enabled) in [
                (-1.0, crate::tr!("ui-previous"), icon::CHEVRON_LEFT, x > 0.5),
                (
                    1.0,
                    crate::tr!("ui-next"),
                    icon::CHEVRON_RIGHT,
                    x < max - 0.5,
                ),
            ] {
                let r = ui.add_enabled(
                    enabled,
                    egui::Button::new(egui::RichText::new(glyph).font(theme::icon_font(18.0)))
                        .min_size(vec2(32.0, 32.0))
                        .corner_radius(16),
                );
                if widgets::named(r, label).clicked() {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(key, (x + dir * room * 0.8).clamp(0.0, max)));
                }
            }
        }
    });
    changed
}

pub(super) fn loading(ui: &mut Ui, search: bool) {
    let area = ui.available_rect_before_wrap();
    let width = (area.width() - 34.0).max(110.0);
    let row = search && width >= 550.0;
    let (count, w) = if row {
        (1, (width * 0.4).min(500.0))
    } else {
        row_layout(width, false)
    };
    let h = w * 9.0 / 16.0;
    let left = area.left()
        + 6.0
        + if search {
            (width - 1250.0).max(0.0) * 0.5
        } else {
            0.0
        };
    let mut y = area.top() + 10.0;
    while y < area.bottom() {
        for i in 0..count {
            let x = left + i as f32 * (w + gap());
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(x, y), vec2(w, h)),
                crate::preset::active().app.thumb_radius,
                theme::glass(0.08),
            );
            let at = if row {
                pos2(x + w + 16.0, y + 6.0)
            } else {
                pos2(x, y + h + 12.0)
            };
            for (dy, frac) in [(0.0, 0.8), (24.0, 0.45)] {
                ui.painter().rect_filled(
                    Rect::from_min_size(at + vec2(0.0, dy), vec2(w * frac, 14.0)),
                    6,
                    theme::glass(0.1),
                );
            }
        }
        y += h + if row { gap() } else { 92.0 + gap() };
    }
}

pub(super) fn empty(ui: &mut Ui, glyph: char, label: &str, action: &str) -> bool {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.28).min(180.0));
        let (area, _) = ui.allocate_exact_size(vec2(60.0, 60.0), Sense::hover());
        ui.painter()
            .circle_filled(area.center(), 30.0, theme::glass(0.07));
        widgets::icon_at(ui, area.center(), glyph, 28.0, theme::text());
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(label)
                .font(theme::semibold(16.0))
                .color(theme::text()),
        );
        ui.add_space(12.0);
        widgets::pill(ui, action, None, true).clicked()
    })
    .inner
}

pub(super) fn search(app: &mut App, ui: &mut Ui, page: &mut crate::yt::SearchPage) {
    use super::yt_nav::Route;
    let mut change = None;
    ui.add_space(5.0);
    let avail = (ui.available_width() - 34.0).max(110.0);
    let inset = 6.0 + (avail - 1250.0).max(0.0) * 0.5;
    ui.horizontal(|ui| {
        ui.add_space(inset);
        let width = avail.min(1250.0);
        let filters = !page.groups.is_empty() || page.query.params.is_some();
        let room = if filters {
            (width - 100.0).max(70.0)
        } else {
            width
        };
        ui.allocate_ui(vec2(room, 34.0), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("yt-refinements")
                .max_width(room)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if page.chips.is_empty()
                            && (page.query.chip.is_some() || page.query.params.is_some())
                            && chip(ui, crate::tr!("yt-all"), false).clicked()
                        {
                            change = Some(page.query.text.as_str().into());
                        }
                        for choice in &page.chips {
                            if chip(ui, &choice.label, choice.selected).clicked()
                                && !choice.selected
                            {
                                change = Some(choice.target.clone());
                            }
                        }
                    });
                });
        });
        if filters {
            let menu = chip(ui, crate::tr!("yt-filters"), page.query.params.is_some());
            widgets::menu_popup(&menu).show(|ui| {
                widgets::menu_body(ui, 240.0);
                egui::ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() - 160.0).max(90.0))
                    .show(ui, |ui| {
                        if widgets::menu_action(ui, None, crate::tr!("yt-reset-filters")) {
                            change = Some(page.query.text.as_str().into());
                        }
                        for (group, options) in &page.groups {
                            widgets::menu_divider(ui);
                            ui.label(
                                egui::RichText::new(group)
                                    .color(theme::text_dim())
                                    .font(theme::semibold(13.0)),
                            );
                            for option in options {
                                if widgets::menu_action(
                                    ui,
                                    option.selected.then_some(icon::CHECK),
                                    &option.label,
                                ) {
                                    change = Some(option.target.clone());
                                }
                            }
                        }
                    });
            });
        }
    });
    if let Some(suggestion) = &page.did_you_mean {
        ui.add_space(14.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(inset);
            ui.label(crate::tr!("yt-did-you-mean"));
            let color = if theme::light() {
                Color32::from_rgb(5, 82, 175)
            } else {
                Color32::from_rgb(77, 168, 255)
            };
            if ui
                .link(egui::RichText::new(&suggestion.text).color(color).strong())
                .clicked()
            {
                change = Some(suggestion.clone());
            }
        });
    }
    if let Some((corrected, literal)) = &page.correction {
        ui.add_space(14.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(inset);
            ui.visuals_mut().hyperlink_color = if theme::light() {
                Color32::from_rgb(5, 82, 175)
            } else {
                Color32::from_rgb(77, 168, 255)
            };
            ui.label(crate::tr!("yt-showing-results"));
            if ui.link(corrected).clicked() {
                change = Some(corrected.as_str().into());
            }
            ui.add_space(8.0);
            let label = crate::tr!("yt-original-query", query = literal.text.clone());
            if ui.link(label).clicked() {
                change = Some(literal.clone());
            }
        });
    }
    if let Some(q) = change {
        app.yt_visit(Route::Search(q));
        return;
    }
    if page.broad {
        app.yt_hover(ui, None);
        if empty(
            ui,
            icon::SEARCH,
            crate::tr!("yt-no-close"),
            crate::tr!("yt-show-broad"),
        ) {
            page.broad = false;
        }
        return;
    }
    if page.feed.items.is_empty() && page.channels.is_empty() && page.lists.is_empty() {
        app.yt_hover(ui, None);
        if empty(
            ui,
            icon::SEARCH,
            crate::tr!("yt-no-results"),
            crate::tr!("settings-search"),
        ) {
            app.search_refocus = true;
        }
        return;
    }
    let more = content(app, ui, &page.feed.items, true, Some(page), None);
    if more && let Some(next) = &page.feed.next {
        page.failed_more = false;
        app.yt_request(crate::backend::Req::YtMore(crate::yt::More::Search(
            next.clone(),
        )));
    }
}

pub(super) fn paged(app: &mut App, ui: &mut Ui, feed: &crate::yt::HomeFeed, rows: bool) {
    if content(app, ui, &feed.items, rows, None, Some(feed))
        && let Some(next) = feed.following()
    {
        app.yt_request(crate::backend::Req::YtMore(next));
    }
}

pub(super) fn page_end(app: &App, ui: &mut Ui, failed: bool) -> bool {
    continuation_end(app, ui, failed, false)
}

fn continuation_end(app: &App, ui: &mut Ui, failed: bool, manual: bool) -> bool {
    ui.vertical_centered(|ui| {
        if app.yt_requests.waiting(Slot::More) {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(280.), 6.), Sense::hover());
            ui.painter().rect_filled(r, 3, theme::glass(0.12));
            false
        } else if failed {
            ui.button(crate::tr!("ui-try-again")).clicked()
        } else if manual {
            ui.button(crate::tr!("yt-more")).clicked()
        } else {
            ui.next_widget_position().y < ui.clip_rect().bottom() + 420.0
        }
    })
    .inner
}

fn shelf_range(len: usize, count: usize, offset: usize) -> std::ops::Range<usize> {
    let first = offset.min(len.saturating_sub(count));
    first..(first + count).min(len)
}

/// Rows above and below the clip have a known height. One spacer per
/// side keeps scrolling independent of the number of cards already loaded.
fn row_window(top: f32, pitch: f32, rows: usize, clip: egui::Rangef) -> std::ops::Range<usize> {
    let first = (((clip.min - top) / pitch).floor() as usize).min(rows);
    let end = (((clip.max - top) / pitch).ceil() as usize).clamp(first, rows);
    first..end
}

// A mixed feed presents a single horizontal shelf. A Shorts-only search
// can have many vertical rows below the same heading.
fn shelf_rows(search: bool, all_shorts: bool, len: usize, columns: usize) -> usize {
    if search && all_shorts { len.div_ceil(columns) } else { 1 }
}

fn content(
    app: &mut App,
    ui: &mut Ui,
    items: &[VideoItem],
    search: bool,
    page: Option<&crate::yt::SearchPage>,
    browse: Option<&crate::yt::HomeFeed>,
) -> bool {
    let mut more = false;
    let pager = page.map(|p| &p.feed).or(browse).map(|f| &f.shelf);
    let mut destination = None;
    let mut input = Input::default();
    let key = match &app.yt_nav.current {
        super::yt_nav::Route::Search(q) => ui.scope_id().with(("yt-search", q)),
        super::yt_nav::Route::History => ui.scope_id().with("yt-history"),
        super::yt_nav::Route::Browse(section) => ui.scope_id().with(("yt-browse", section)),
        _ => ui.scope_id().with(("yt-home", app.yt_home_epoch)),
    };
    let now = ui.input(|i| i.time);
    let started = key.with(("first-cards", items.first().map(|v| &v.id)));
    let since = ui.ctx().data_mut(|d| {
        *d.get_temp_mut_or_default::<Option<f64>>(started)
            .get_or_insert(now)
    });
    let entering = !theme::anim_off() && now - since < theme::secs(1.25);
    if entering {
        app.full_rate_frame = true;
    }
    let mut sequence = 0;
    let scrolled = egui::ScrollArea::vertical()
        .id_salt(key)
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(if search { 18.0 } else { 10.0 });
            let available = (ui.available_width() - 34.0).max(110.0);
            let width = if search {
                available.min(1250.0)
            } else {
                available
            };
            let inset = 6.0 + (available - width) * 0.5;
            if let Some(page) = page {
                use crate::yt::Section;
                let mixed = !items.is_empty();
                for (entries, channels) in [(&page.channels, true), (&page.lists, false)] {
                    if entries.is_empty() {
                        continue;
                    }
                    let mut cards = |ui: &mut Ui| {
                        ui.add_space(inset);
                        for (id, title) in entries {
                            let glyph = if channels {
                                icon::CIRCLE_USER
                            } else {
                                icon::LIST_MUSIC
                            };
                            if widgets::pill(ui, title, Some(glyph), false).clicked() {
                                destination = Some(if channels {
                                    Section::Channel(id.clone())
                                } else {
                                    Section::Playlist(id.clone())
                                });
                            }
                            ui.add_space(8.0);
                        }
                    };
                    if mixed {
                        egui::ScrollArea::horizontal()
                            .id_salt(("collections", channels))
                            .show(ui, |ui| {
                                ui.horizontal(&mut cards);
                            });
                    } else {
                        cards(ui);
                    }
                    ui.add_space(12.0);
                }
            }
            let grouped = super::perf::mark();
            let spacing = gap();
            let wide_search = search && width >= 550.0;
            let normal_layout = if wide_search { (1, width) } else { row_layout(width, false) };
            let short_layout = row_layout(width, true);
            for (group, section) in items.chunk_by(|a, b| a.short == b.short).enumerate() {
                let shorts = section[0].short;
                let row = wide_search && !shorts;
                let (count, w) = if shorts { short_layout } else { normal_layout };
                let h = if shorts {
                    w * 1.5 + 76.0
                } else if row {
                    (w * 0.4).min(500.0) * 9.0 / 16.0
                } else {
                    w * 9.0 / 16.0 + 92.0
                };
                let mut visible = section;
                let mut slide = 0.0;
                let mut columns = count;
                let shorts_started = super::perf::mark();
                let pitch = h + spacing;
                if shorts {
                    let all_shorts = section.len() == items.len();
                    let rows = shelf_rows(search, all_shorts, section.len(), count);
                    let top = ui.next_widget_position().y;
                    let clip = ui.clip_rect();
                    if top > clip.bottom() || top + 60.0 + pitch * (rows as f32) < clip.top() {
                        // Preserve the visible path's addition order even in very long feeds.
                        ui.add_space(60.0);
                        ui.add_space(pitch * rows as f32);
                        ui.add_space(24.0);
                        super::perf::add(super::perf::Bucket::Shorts, shorts_started);
                        continue;
                    }
                    let (head, _) = ui.allocate_exact_size(vec2(width, 60.0), Sense::hover());
                    if ui.is_rect_visible(head) {
                        let at = head.left_center() + vec2(inset + 14.0, 0.0);
                        shorts_mark(ui, at, Color32::from_rgb(255, 0, 51), Color32::WHITE);
                        ui.painter().text(
                            at + vec2(20.0, 0.0),
                            Align2::LEFT_CENTER,
                            crate::tr!("yt-shorts"),
                            theme::bold(20.0),
                            theme::text(),
                        );
                    }
                    if !search || !all_shorts {
                        let shelf = key.with(("short-shelf", &section[0].id));
                        let mut offset = ui.ctx().data(|d| d.get_temp::<usize>(shelf).unwrap_or(0));
                        let mut range = shelf_range(section.len(), count, offset);
                        if section.len() - range.end <= count
                            && !app.yt_requests.waiting(Slot::Shelf)
                            && let Some(request) =
                                pager.and_then(|p| p.request(Some(section[0].id.clone())))
                        {
                            app.yt_request(crate::backend::Req::YtShelf(request));
                        }
                        for (right, enabled, label, glyph, dx) in [
                            (
                                false,
                                range.start > 0,
                                crate::tr!("yt-previous-short"),
                                icon::CHEVRON_LEFT,
                                64.0,
                            ),
                            (
                                true,
                                range.end < section.len(),
                                crate::tr!("yt-next-short"),
                                icon::CHEVRON_RIGHT,
                                21.0,
                            ),
                        ] {
                            if section.len() <= count {
                                break;
                            }
                            let center = head.right_center() + vec2(inset - dx, 0.0);
                            let r = Rect::from_center_size(center, vec2(38.0, 38.0));
                            let resp = widgets::named(
                                ui.interact(
                                    r,
                                    shelf.with(right),
                                    if enabled {
                                        Sense::click()
                                    } else {
                                        Sense::hover()
                                    },
                                ),
                                label,
                            );
                            ui.painter().circle_filled(
                                center,
                                19.0,
                                theme::glass(if enabled && resp.hovered() {
                                    0.23
                                } else {
                                    0.10
                                }),
                            );
                            widgets::icon_at(
                                ui,
                                center,
                                glyph,
                                19.0,
                                if enabled {
                                    theme::text()
                                } else {
                                    theme::text_dim()
                                },
                            );
                            if enabled
                                && resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(label)
                                    .clicked()
                            {
                                offset = if right {
                                    range.end
                                } else {
                                    range.start.saturating_sub(count)
                                };
                                range = shelf_range(section.len(), count, offset);
                                ui.ctx().data_mut(|d| d.insert_temp(shelf, range.start));
                            }
                        }
                        let position = if theme::anim_off() {
                            range.start as f32
                        } else {
                            ui.ctx()
                                .animate_value_with_time(
                                    shelf.with("slide"),
                                    range.start as f32,
                                    theme::secs(0.28) as f32,
                                )
                                .clamp(0.0, section.len().saturating_sub(count) as f32)
                        };
                        if position != range.start as f32 {
                            app.full_rate_frame = true;
                        }
                        let first = position.floor() as usize;
                        let end = (position.ceil() as usize + count).min(section.len());
                        visible = &section[first..end];
                        slide = position.fract() * (w + spacing);
                        columns = visible.len().max(1);
                    }
                }
                super::perf::add(super::perf::Bucket::Shorts, shorts_started);
                let rows = visible.len().div_ceil(columns);
                let window = row_window(
                    ui.next_widget_position().y,
                    pitch,
                    rows,
                    ui.clip_rect().y_range(),
                );
                if window.start > 0 {
                    ui.add_space(pitch * window.start as f32);
                }
                for index in window.clone() {
                    let chunk =
                        &visible[index * columns..((index + 1) * columns).min(visible.len())];
                    let (space, _) = ui.allocate_exact_size(vec2(width, pitch), Sense::hover());
                    for (i, item) in chunk.iter().enumerate() {
                        let rect = Rect::from_min_size(
                            space.min + vec2(inset + i as f32 * (w + spacing) - slide, 0.0),
                            vec2(w, h),
                        );
                        ui.push_id((key, group, &item.id), |ui| {
                            if slide > 0.0 {
                                ui.set_clip_rect(ui.clip_rect().intersect(Rect::from_min_size(
                                    space.min + vec2(inset, 0.0),
                                    vec2(width, pitch),
                                )));
                            }
                            super::arrive::item(
                                ui,
                                entering.then_some(since),
                                sequence.min(6),
                                12.0,
                                |ui| card(ui, item, rect, row, &mut app.yt_preview, &mut input),
                            );
                        });
                        sequence += 1;
                    }
                }
                if window.end < rows {
                    ui.add_space(pitch * (rows - window.end) as f32);
                }
                ui.add_space(if shorts { 24.0 } else { 0.0 });
            }
            super::perf::add(super::perf::Bucket::Group, grouped);
            if let Some(page) = page
                && page.feed.next.is_some()
            {
                more = page_end(app, ui, page.failed_more);
            } else if let Some(feed) = browse
                && feed.following().is_some()
            {
                more = continuation_end(app, ui, feed.failed_more, feed.manual_more);
            }
        });
    // Dev hook: `YTM_LOG_SCROLL=1` logs the feed's scroll offset five times a second,
    // so a benchmark can show that its input moved the page, how far, and that leaving
    // and coming back kept the place.
    if super::dev::dev_var("YTM_LOG_SCROLL").is_some() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static LAST: AtomicU64 = AtomicU64::new(0);
        // Wall clock: egui's input time can stand still on timer-only frames.
        let stamp = super::perf::epoch_ms();
        if stamp.saturating_sub(LAST.load(Ordering::Relaxed)) >= 200 {
            LAST.store(stamp, Ordering::Relaxed);
            log::info!("scroll at={stamp} y={:.1}", scrolled.state.clamped_offset().y);
        }
    }
    if input.copied {
        app.toast(crate::tr!("status-link-copied"));
    }
    let navigated = input.open.is_some()
        || input.channel.is_some()
        || input.chapter.is_some()
        || destination.is_some();
    if let Some(section) = destination {
        app.yt_visit(super::yt_nav::Route::Browse(section));
    } else if let Some(id) = input.channel {
        app.yt_visit(super::yt_nav::Route::Browse(crate::yt::Section::Channel(
            id,
        )));
    } else if let Some((id, start)) = input.chapter {
        app.yt_visit(super::yt_nav::Route::Watch(id));
        app.yt_initial_position = f64::from(start);
    } else if let Some((id, short)) = input.open {
        let start = if app.yt_preview.dwell.id() == Some(&id) && app.yt_preview.frame.is_some() {
            app.yt_preview.position
        } else {
            0.0
        };
        if short {
            app.yt_reel_pager = pager.cloned().unwrap_or_default();
            app.yt_shorts = Some(items.iter().filter(|i| i.short).cloned().collect());
            app.yt_visit(super::yt_nav::Route::Short(id));
        } else {
            app.yt_visit(super::yt_nav::Route::Watch(id));
            app.yt_initial_position = start;
        }
    } else {
        app.yt_hover(ui, input.hovered.as_deref());
    }
    more && !navigated
}

pub(super) fn browse(app: &mut App, ui: &mut Ui, section: crate::yt::Section) {
    use super::yt_nav::Route;
    use crate::yt::Section;
    let title = app
        .yt_browse
        .as_ref()
        .and_then(|b| b.name.as_deref())
        .unwrap_or(section.label());
    ui.add(egui::Label::new(egui::RichText::new(title).font(theme::bold(22.0))).truncate());
    ui.add_space(12.0);
    if section == Section::Downloads {
        egui::ScrollArea::vertical()
            .id_salt("yt-files")
            .show(ui, |ui| {
                for job in app.yt_jobs.iter().filter(|j| !j.done) {
                    ui.label(&job.title);
                    ui.label(&job.message);
                }
                if app.yt_files.is_empty()
                    && app.yt_jobs.iter().all(|j| j.done)
                    && empty(
                        ui,
                        icon::DOWNLOAD,
                        crate::tr!("yt-empty-downloads"),
                        crate::tr!("settings-home"),
                    )
                {
                    app.yt_visit(Route::Home);
                }
                for entry in app.yt_files.iter().rev() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(&entry.title).font(theme::semibold(15.0)));
                        ui.label(format!("{}p", entry.height));
                        if ui.button(crate::tr!("nav-open-folder")).clicked()
                            && let Some(directory) = std::path::Path::new(&entry.path).parent()
                        {
                            crate::downloads::open_dir(directory);
                        }
                    });
                    ui.add_space(14.0);
                }
            });
        return;
    }
    if section == Section::You {
        ui.horizontal_wrapped(|ui| {
            if chip(ui, crate::tr!("nav-history"), false).clicked() {
                app.yt_visit(Route::History);
            }
            for dest in [
                Section::Playlists,
                Section::WatchLater,
                Section::Liked,
                Section::Downloads,
            ] {
                if chip(ui, dest.label(), false).clicked() {
                    app.yt_visit(Route::Browse(dest));
                }
            }
        });
        ui.add_space(14.0);
        if app.yt_nav.current != Route::Browse(Section::You) {
            return;
        }
    }
    if section.private() && !app.logged_in {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.25);
            ui.label(if section == Section::History {
                crate::tr!("yt-account-history")
            } else {
                crate::tr!("yt-library-sign-in")
            });
            ui.add_space(12.0);
            if widgets::pill(
                ui,
                crate::tr!("nav-sign-in"),
                Some(icon::CIRCLE_USER),
                false,
            )
            .clicked()
            {
                app.start_sign_in(ui.ctx());
            }
        });
        return;
    }
    let Some(page) = app.yt_browse.take() else {
        if !app.yt_requests.waiting(Slot::Feed) {
            app.yt_request(crate::backend::Req::YtBrowse(section));
        }
        loading(ui, false);
        return;
    };
    if !page.lists.is_empty() {
        egui::ScrollArea::vertical()
            .id_salt(("yt-lists", &section))
            .max_height(ui.available_height() * if page.feed.items.is_empty() { 1.0 } else { 0.3 })
            .show(ui, |ui| {
                for (id, title) in &page.lists {
                    if widgets::pill(ui, title, Some(icon::LIST_MUSIC), false).clicked() {
                        app.yt_visit(Route::Browse(Section::Playlist(id.clone())));
                    }
                }
            });
    }
    if app.yt_nav.current != Route::Browse(section.clone()) {
        return;
    }
    if page.feed.subscribed_channels.is_some() && !page.feed.items.is_empty() {
        ui.label(crate::tr!("yt-from-subscriptions"));
        ui.add_space(8.0);
    }
    if !page.feed.items.is_empty() {
        let rows = matches!(
            section,
            Section::Playlist(_) | Section::WatchLater | Section::Liked
        );
        paged(app, ui, &page.feed, rows);
    } else if section == Section::Subscriptions && let Some(next) = page.feed.following() {
        if app.yt_requests.waiting(Slot::More) {
            loading(ui, false);
        } else {
            let (message, action) = if page.feed.failed_more {
                (crate::tr!("yt-subscriptions-unavailable"), crate::tr!("ui-try-again"))
            } else {
                (crate::tr!("yt-subscriptions-continue"), crate::tr!("yt-more"))
            };
            if empty(ui, icon::RADIO, message, action) {
                app.yt_request(crate::backend::Req::YtMore(next));
            }
            subscriptions_web(ui);
        }
    } else if page.lists.is_empty() {
        let official = match &section {
            Section::Subscriptions => Some(("subscriptions", crate::tr!("yt-empty-subs"))),
            Section::History => Some(("history", crate::tr!("yt-remote-history-empty"))),
            _ => None,
        };
        let message = page
            .feed
            .notice
            .as_deref()
            .or(official.map(|(_, msg)| msg))
            .unwrap_or(crate::tr!("yt-empty-library"));
        if empty(ui, icon::RADIO, message, crate::tr!("ui-try-again")) {
            app.yt_enter(true);
            return;
        }
        if let Some((path, _)) = official {
            ui.vertical_centered(|ui| {
                ui.hyperlink_to(
                    crate::tr!("yt-view-web"),
                    format!("https://www.youtube.com/feed/{path}"),
                );
            });
        }
    }
    if app.yt_nav.current == Route::Browse(section) {
        app.yt_browse = Some(page);
    }
}

pub(super) fn subscriptions_web(ui: &mut Ui) {
    ui.vertical_centered(|ui| {
        ui.hyperlink_to(crate::tr!("yt-view-web"), "https://www.youtube.com/feed/subscriptions");
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_shorts_search_keeps_every_vertical_row_when_clipped() {
        assert_eq!(super::shelf_rows(true, true, 21, 5), 5);
        assert_eq!(super::shelf_rows(true, false, 21, 5), 1);
        assert_eq!(super::shelf_rows(false, true, 21, 5), 1);
    }

    use super::*;

    #[test]
    fn a_long_grid_only_lays_out_intersecting_rows() {
        let clip = egui::Rangef::new(50.0, 650.0);
        assert_eq!(row_window(-10_020.0, 100.0, 10000, clip), 100..107);
        assert_eq!(row_window(-10_020.0, 100.0, 90, clip), 90..90);
        assert_eq!(row_window(650.0, 100.0, 27, clip), 0..0);
        assert_eq!(row_window(50.0, 100.0, 10, clip), 0..6);
    }

    #[test]
    fn shelf_moves_to_the_last_full_row_and_clamps_after_resize() {
        assert_eq!(shelf_range(9, 5, 0), 0..5);
        assert_eq!(shelf_range(9, 5, 5), 4..9);
        assert_eq!(shelf_range(9, 5, 4usize.saturating_sub(5)), 0..5);
        assert_eq!(shelf_range(3, 5, 4), 0..3);
    }

    #[test]
    fn hover_requires_a_stationary_dwell_and_resets_on_scroll() {
        let mut hover = Dwell::default();
        assert!(!hover.update(Some("A"), 0.0));
        assert!(!hover.update(Some("B"), 0.25));
        assert!(!hover.update(None, 0.72));
        assert!(!hover.update(Some("B"), 0.80));
        assert!(hover.update(Some("B"), 1.60));
        assert!(!hover.update(Some("B"), 1.90), "no duplicate requests");
        assert!(!hover.update(None, 2.05));
        assert_eq!(hover.id(), None);
    }

    #[test]
    fn grid_uses_the_reference_sizes_without_clipping_narrow_windows() {
        assert_eq!(row_layout(640., false).0, 2);
        for width in [882., 902., 1068., 1238., 1616.] {
            assert_eq!(row_layout(width, false).0, 3);
        }
        assert_eq!(row_layout(1780., false).0, 4);
        assert_eq!(row_layout(1068., true).0, 5);
        assert_eq!(row_layout(1616.0, false), (3, 528.0));
        let (count, width) = row_layout(1616.0, true);
        assert_eq!(count, 5);
        assert!((width - 310.4).abs() < 0.01);
        for available in [280.0, 440.0, 685.0, 763.0, 1370.0, 1900.0] {
            for shorts in [true, false] {
                let (n, w) = row_layout(available, shorts);
                assert!(w > 0.0 && w * n as f32 + (n - 1) as f32 * 16.0 <= available + 0.01);
            }
        }
    }

    #[test]
    fn preview_duration_handles_hour_long_uploads_and_live_badges() {
        assert_eq!(seconds("3:52:32"), Some(13952.0));
        assert_eq!(seconds("1:03"), Some(63.0));
        assert_eq!(seconds("LIVE"), None);
        assert_eq!(seconds("3:99"), None);
    }
}
