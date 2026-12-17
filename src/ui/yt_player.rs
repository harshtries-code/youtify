//! Watch controls. All input paths dispatch the same player commands.
use super::{App, pages, widgets};
use crate::{
    audio::AudioCmd,
    theme::{self, icon},
};
use egui::{Align2, Color32, Key, Rect, Sense, Ui, pos2, vec2};
use std::time::Duration;

pub(super) fn fmt_time(seconds: u32) -> String {
    if seconds < 3600 {
        super::fmt_time(seconds)
    } else {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Command {
    Toggle,
    Mute,
    Louder(f32),
    Volume(f32),
    Speed(i8),
    Quality(u32),
    Audio(u8),
    Ambient,
    Skip(f32),
    Fraction(f32),
    Fullscreen,
    Theater,
    Next,
    PreviousShort,
    Autoplay,
}

impl Command {
    fn target(self, position: f32, duration: f32) -> Option<f32> {
        if !duration.is_finite() || duration <= 0.0 {
            return None;
        }
        let target = match self {
            Self::Skip(secs) => position + secs,
            Self::Fraction(part) => part * duration,
            _ => return None,
        };
        Some(target.clamp(0.0, duration))
    }
}

fn shortcut(key: Key, repeat: bool, editing: bool) -> Option<Command> {
    use Command::*;
    if editing {
        return None;
    }
    Some(match key {
        Key::ArrowLeft => Skip(-5.0),
        Key::ArrowRight => Skip(5.0),
        Key::ArrowUp => Louder(0.05),
        Key::ArrowDown => Louder(-0.05),
        Key::J => Skip(-10.0),
        Key::L => Skip(10.0),
        _ if repeat => return None,
        Key::Space | Key::K => Toggle,
        Key::F => Fullscreen,
        Key::M => Mute,
        Key::T => Theater,
        _ => {
            let keys = [
                Key::Num0,
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
            ];
            Fraction(keys.iter().position(|&k| k == key)? as f32 / 10.0)
        }
    })
}

#[derive(Default)]
struct Surface {
    deadline: Option<f64>,
}

impl Surface {
    fn input(&mut self, now: f64, click: bool, double: bool) -> Option<Command> {
        if double {
            self.deadline = None;
            return Some(Command::Fullscreen);
        }
        if click {
            self.deadline = Some(now + 0.30);
        }
        self.deadline
            .take_if(|t| now >= *t)
            .map(|_| Command::Toggle)
    }
}

fn contain(frame: Rect, video: egui::Vec2) -> Rect {
    let scale = (frame.width() / video.x).min(frame.height() / video.y);
    Rect::from_center_size(frame.center(), video * scale)
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub quality: u32,
    pub aac: bool,
    pub audio_quality: u8,
    pub shorts_quality: u32,
    pub lights: bool,
    pub light_strength: u8,
    pub light_color: u8,
    pub seek: u8,
    pub pip_seek: bool,
    pub pip_next: bool,
    pub pip_back: bool,
    pub previews: bool,
    pub report_plays: bool,
    pub floating: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            quality: 0,
            aac: false,
            audio_quality: 0,
            shorts_quality: 0,
            lights: true,
            light_strength: 40,
            light_color: 0,
            seek: 10,
            pip_seek: true,
            pip_next: true,
            pip_back: true,
            previews: true,
            report_plays: false,
            floating: true,
        }
    }
}

impl Preferences {
    pub fn interval(&self) -> f32 {
        match self.seek {
            5 | 10 | 15 | 30 => f32::from(self.seek),
            _ => 10.0,
        }
    }
    pub fn audio_label(mode: u8) -> &'static str {
        match mode {
            1 => crate::tr!("yt-standard"),
            2 => crate::tr!("yt-saver"),
            _ => crate::tr!("yt-best"),
        }
    }
    pub fn effective(&self, short: bool) -> u32 {
        if short && self.shorts_quality != 0 {
            self.shorts_quality
        } else {
            self.quality
        }
    }
    pub fn limit(&self, short: bool) -> u32 {
        match self.effective(short) {
            // The player can offer a nonstandard source size (e.g. a cropped upload).
            n @ 1..=2160 => n,
            _ => 1080,
        }
    }
    pub fn options() -> &'static [u32] {
        if cfg!(feature = "mpv-hw") {
            &[0, 2160, 1440, 1080, 720, 480, 360]
        } else {
            &[0, 720, 480, 360]
        }
    }
    pub fn label(height: u32) -> String {
        if height == 0 {
            crate::tr!("yt-automatic").into()
        } else {
            format!("{height}p")
        }
    }
}

#[derive(Default)]
pub(super) struct Controls {
    screen: Surface,
    last_active: f64,
    flash: Option<(f64, char)>,
    drag: Option<f32>,
    remaining: bool,
    unmute: Option<f32>,
    /// Quarter steps from normal speed. The two playback engines share
    /// the range supported by the audio time stretcher.
    rate: i8,
    pub paused: bool,
    pub theater: bool,
    pub started: bool,
    pub formats: Option<crate::innertube::HdFormats>,
    waiting_since: Option<f64>,
    #[cfg(feature = "mpv-hw")]
    pub stream_duration: f32,
    #[cfg(feature = "mpv-hw")]
    pub segmented: bool,
    #[cfg(feature = "mpv-hw")]
    progress: PictureProgress,
}

// The playback clock can keep running on audio alone. Track video updates
// independently, allowing for low frame rates, buffering and explicit seeks.
#[cfg(feature = "mpv-hw")]
#[derive(Default)]
struct PictureProgress {
    serial: u64,
    position: f64,
    since: Option<f64>,
}

#[cfg(feature = "mpv-hw")]
impl PictureProgress {
    fn stalled(&mut self, now: f64, serial: u64, position: f64, active: bool) -> bool {
        if !active || self.serial != serial || position < self.position {
            self.serial = serial;
            self.position = position;
            self.since = None;
            return false;
        }
        let elapsed = now - *self.since.get_or_insert(now);
        elapsed >= 3.0 && position - self.position >= 1.0
    }
}

impl Controls {
    pub(super) fn speed(&self) -> f32 {
        1.0 + f32::from(self.rate) * 0.25
    }

    fn adjusted(&self, steps: i8) -> i8 {
        self.rate.saturating_add(steps).clamp(-2, 4)
    }

    pub(super) fn reset(&mut self) {
        *self = Self {
            theater: self.theater,
            unmute: self.unmute,
            rate: self.rate,
            ..Default::default()
        };
    }
}

impl App {
    pub(super) fn yt_active(&self) -> bool {
        #[cfg(feature = "mpv-hw")]
        if self.yt_hd.is_some() {
            return true;
        }
        self.yt_video.is_some() || self.yt_requests.waiting(crate::yt::Slot::Stream)
    }

    pub(super) fn yt_clock(&self) -> (f32, f32) {
        #[cfg(feature = "mpv-hw")]
        if self.yt_hd.is_some()
            && let Some(player) = &self.yt_mpv
        {
            let duration = player.duration() as f32;
            let total = if duration.is_finite() && duration > 0.0 {
                duration
            } else {
                self.yt_controls.stream_duration
            };
            return (player.time_pos() as f32, total);
        }
        // AudioStatus::started also checks the current playing flag. A paused
        // video still owns its clock, including seeks made while paused.
        if self.yt_video.is_some() && self.yt_controls.started {
            let status = &self.audio.status;
            return (
                status.position_smooth().as_secs_f32(),
                status.duration().unwrap_or_default().as_secs_f32(),
            );
        }
        (0.0, 0.0)
    }

    pub(super) fn yt_start(&mut self, id: String) {
        if let Some(media) = &self.media {
            media.set_direct(false);
        }
        if !self.yt_active() && self.current().is_some() && self.resume_at.is_none() {
            self.yt_take_audio();
        }
        self.yt_floating_short = self.yt_nav.current.shorts();
        self.yt_controls.reset();
        self.yt_load_started = Some(std::time::Instant::now());
        self.yt_resolution = None;
        #[cfg(feature = "mpv-hw")]
        if self.yt_mpv.is_some() {
            self.yt_request(crate::backend::Req::YtHdStream { video_id: id, segmented: false });
            return;
        }
        pages::yt_play(self, &id);
    }

    // Invalidate the old audio generation and drop its texture before
    // requesting a replacement. A floating player still owns its watch data.
    pub(super) fn yt_recover_picture(&mut self, id: String, position: f64) {
        let watch = self.yt_watch.take();
        pages::yt_stop(self);
        self.yt_watch = watch;
        self.yt_initial_position = position.max(0.0);
        self.yt_controls.started = false;
        self.yt_controls.waiting_since = None;
        #[cfg(feature = "mpv-hw")]
        if self.yt_mpv.is_some() && !self.yt_controls.segmented {
            self.yt_controls.segmented = true;
            self.yt_controls.progress = Default::default();
            self.yt_load_started = Some(std::time::Instant::now());
            log::info!("YouTube switching to segmented playback at {:.2}s", self.yt_initial_position);
            self.yt_request(crate::backend::Req::YtHdStream { video_id: id, segmented: true });
            return;
        }
        let _ = id;
        if self.yt_watch_id().is_some() {
            self.yt_failed = Some(crate::tr!("yt-video-unavailable").into());
        } else {
            self.yt_watch = None;
            self.toast(crate::tr!("yt-video-unavailable"));
        }
    }

    pub(super) fn yt_pause(&mut self, paused: bool) {
        self.yt_controls.paused = paused;
        #[cfg(feature = "mpv-hw")]
        if self.yt_hd.is_some()
            && let Some(player) = &mut self.yt_mpv
        {
            let _ = if paused {
                player.pause_async()
            } else {
                player.unpause_async()
            };
            return;
        }
        if self.yt_video.is_some() {
            self.audio.send(if paused {
                AudioCmd::Pause
            } else {
                AudioCmd::Resume
            });
        }
    }

    pub(super) fn yt_volume(&mut self, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        self.audio.set_volume(volume);
        if volume > 0.0 {
            self.yt_controls.unmute = Some(volume);
        }
        #[cfg(feature = "mpv-hw")]
        if self.yt_hd.is_some()
            && let Some(p) = &mut self.yt_mpv
        {
            let _ = p.set_volume_async(f64::from(volume) * 100.0);
        }
    }

    pub(super) fn yt_media_event(&mut self, ctx: &egui::Context, event: &souvlaki::MediaControlEvent) -> bool {
        use souvlaki::MediaControlEvent as Event;
        if !self.yt_active() {
            return false;
        }
        let visible_watch = self.service == crate::service::Service::YouTube && self.yt_watch_id().is_some();
        match event {
            Event::Play => self.yt_pause(false),
            Event::Pause | Event::Stop => self.yt_pause(true),
            Event::Toggle => self.yt_pause(!self.yt_controls.paused),
            Event::Next => {
                if visible_watch {
                    self.yt_command(ctx, Command::Next);
                } else if self.yt_preferences.pip_next && !self.yt_floating_short
                    && self.yt_watch.as_ref().is_some_and(|watch| !watch.up_next.is_empty())
                {
                    self.yt_restore();
                    self.yt_command(ctx, Command::Next);
                }
            }
            Event::Previous => {
                if visible_watch && self.yt_nav.current.shorts() {
                    self.yt_command(ctx, Command::PreviousShort);
                }
            }
            Event::SetVolume(volume) => {
                if let Some(volume) = crate::media::volume_from_os(*volume) {
                    self.yt_volume(volume);
                }
            }
            Event::Seek(_) | Event::SeekBy(..) | Event::SetPosition(_) => {
                let (position, duration) = self.yt_clock();
                if let (Ok(position), Ok(length)) = (Duration::try_from_secs_f32(position), Duration::try_from_secs_f32(duration))
                    && !length.is_zero()
                    && let Some(target) = crate::media::seek_target(event, position, length)
                {
                    self.yt_command(ctx, Command::Fraction(target.as_secs_f32() / duration));
                }
            }
            Event::SetShuffle(_) | Event::SetLoopStatus(_) => {}
            _ => return false,
        }
        ctx.request_repaint();
        true
    }

    pub(super) fn yt_command(&mut self, ctx: &egui::Context, command: Command) {
        let Some(id) = self
            .yt_watch_id()
            .map(str::to_owned)
            .or_else(|| self.yt_watch.as_ref().map(|w| w.video_id.clone()))
        else {
            return;
        };
        let now = ctx.input(|i| i.time);
        self.yt_controls.last_active = now;
        let (position, duration) = self.yt_clock();
        log::debug!("YouTube player {command:?} at {position:.2}");
        match command {
            Command::Toggle => {
                if !self.yt_active() {
                    if self.yt_watch.is_none() {
                        return;
                    }
                    self.yt_start(id);
                } else {
                    self.yt_pause(!self.yt_controls.paused);
                }
                self.yt_controls.flash = Some((
                    now,
                    if self.yt_controls.paused {
                        icon::PAUSE
                    } else {
                        icon::PLAY
                    },
                ));
            }
            Command::Mute => {
                let v = self.audio.own_volume();
                if v > 0.0 {
                    self.yt_controls.unmute = Some(v);
                    self.yt_volume(0.0);
                } else {
                    self.yt_volume(self.yt_controls.unmute.unwrap_or(0.5));
                }
            }
            Command::Louder(delta) => self.yt_volume(self.audio.own_volume() + delta),
            Command::Volume(v) => self.yt_volume(v),
            Command::Ambient => self.yt_preferences.lights = !self.yt_preferences.lights,
            Command::Quality(_) | Command::Audio(_) => {
                let prefs = &mut self.yt_preferences;
                let previous = (prefs.effective(self.yt_floating_short), prefs.audio_quality);
                match command {
                    Command::Quality(h) if self.yt_floating_short => prefs.shorts_quality = h,
                    Command::Quality(h) => prefs.quality = h,
                    Command::Audio(mode) => prefs.audio_quality = mode,
                    _ => unreachable!(),
                }
                if previous == (prefs.effective(self.yt_floating_short), prefs.audio_quality) {
                    return;
                }
                if self.yt_active() && self.yt_watch_id().is_some() {
                    let paused = self.yt_controls.paused;
                    let formats = self.yt_controls.formats.take().filter(|f| f.fresh());
                    self.yt_initial_position = f64::from(position);
                    pages::yt_stop(self);
                    if let Some(formats) = formats {
                        self.yt_controls.reset();
                        self.yt_controls.paused = paused;
                        self.yt_load_started = Some(std::time::Instant::now());
                        pages::yt_on_hd(self, id, Some(formats));
                    } else {
                        self.yt_start(id);
                        self.yt_controls.paused = paused;
                    }
                }
            }
            Command::Speed(rate) => {
                self.yt_controls.rate = rate.clamp(-2, 4);
                let speed = self.yt_controls.speed();
                self.audio.set_speed(speed);
                #[cfg(feature = "mpv-hw")]
                if self.yt_hd.is_some()
                    && let Some(player) = &mut self.yt_mpv
                {
                    let _ = player.set_speed_async(speed);
                }
                self.toast(format!("{speed}×"));
            }
            Command::Fullscreen => self.set_fullscreen(ctx, !self.fullscreen),
            Command::Theater => {
                if self.fullscreen {
                    self.set_fullscreen(ctx, false);
                }
                self.yt_controls.theater = !self.yt_controls.theater;
            }
            Command::PreviousShort => self.yt_reel_step(ctx, false),
            Command::Next if self.yt_nav.current.shorts() => self.yt_reel_step(ctx, true),
            Command::Next => {
                if let Some(next) = self.yt_watch.as_ref().and_then(|w| w.up_next.first()) {
                    self.yt_visit(super::yt_nav::Route::video(next));
                }
            }
            Command::Autoplay => self.yt_autoplay = !self.yt_autoplay,
            Command::Skip(_) | Command::Fraction(_) => {
                if let Some(at) = command.target(position, duration) {
                    #[cfg(feature = "mpv-hw")]
                    if self.yt_hd.is_some()
                        && let Some(player) = &mut self.yt_mpv
                    {
                        self.yt_controls.progress = Default::default();
                        let _ = player.seek_absolute_async(f64::from(at));
                        return;
                    }
                    self.audio.send(AudioCmd::Seek(Duration::from_secs_f32(at)));
                }
            }
        }
        ctx.request_repaint();
    }

    pub(super) fn yt_keys(&mut self, ctx: &egui::Context) {
        let editing = ctx.text_edit_focused();
        let focused = ctx.egui_wants_keyboard_input();
        let command = ctx.input(|i| {
            i.events.iter().find_map(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = event
                else {
                    return None;
                };
                if modifiers.shift_only() && !editing && !repeat {
                    return match key {
                        Key::N => Some(Command::Next),
                        Key::Comma => Some(Command::Speed(self.yt_controls.adjusted(-1))),
                        Key::Period => Some(Command::Speed(self.yt_controls.adjusted(1))),
                        _ => None,
                    };
                }
                if !modifiers.is_none()
                    || (focused
                        && matches!(
                            key,
                            Key::Space
                                | Key::ArrowUp
                                | Key::ArrowDown
                                | Key::ArrowLeft
                                | Key::ArrowRight
                        ))
                {
                    return None;
                }
                if self.yt_nav.current.shorts() && !editing {
                    match key {
                        Key::ArrowDown => return (!repeat).then_some(Command::Next),
                        Key::ArrowUp => return (!repeat).then_some(Command::PreviousShort),
                        Key::T => return None,
                        _ => {}
                    }
                }
                shortcut(*key, *repeat, editing).map(|cmd| match cmd {
                    Command::Skip(s) if s.abs() == 10.0 => {
                        Command::Skip(s.signum() * self.yt_preferences.interval())
                    }
                    other => other,
                })
            })
        });
        if let Some(command) = command {
            self.yt_command(ctx, command);
        }
    }
}

/// The same rectangle contains the preview image, decoded picture and all
/// control hit targets. Scaling uses the source aspect, including portrait.
pub(super) fn ratings() -> [(crate::ytm::SongRating, &'static str, char); 2] {
    use crate::ytm::SongRating;
    [
        (
            SongRating::Like,
            crate::tr!("ui-like"),
            super::comments::THUMBS_UP,
        ),
        (
            SongRating::Dislike,
            crate::tr!("yt-dislike"),
            icon::THUMBS_DOWN,
        ),
    ]
}

// Draw translucent samples from the current video texture. No GPU readback.
fn cinema_lights(ui: &Ui, rect: Rect, image: &egui::Image<'_>, prefs: &Preferences) {
    if !prefs.lights || prefs.light_strength == 0 {
        return;
    }
    let tint = match prefs.light_color {
        1 => Color32::from_rgb(255, 171, 94),
        2 => Color32::from_rgb(106, 176, 255),
        _ => Color32::WHITE,
    };
    let intensity = f32::from(prefs.light_strength.min(100)) / 100.0;
    let egui::ImageSource::Texture(texture) = image.source(ui.ctx()) else {
        return;
    };
    // Each sample is a single soft pool. A smooth falloff keeps the glow
    // continuous over the title and clear of the neighboring thumbnails.
    let mut mesh = egui::Mesh::with_texture(texture.id);
    for i in 0..6 {
        let x = (i % 3) as f32;
        let y = (i / 3) as f32;
        let uv = pos2(0.22 + x * 0.28, 0.31 + y * 0.38);
        let center = pos2(
            rect.left() + rect.width() * (0.09 + 0.41 * x),
            rect.top() + rect.height() * (0.10 + 0.8 * y),
        );
        let radius = vec2(rect.width() * 0.6, rect.height() * 0.58);
        let base = mesh.vertices.len() as u32;
        for row in 0..=16 {
            for col in 0..=16 {
                let offset = vec2(col as f32 / 8.0 - 1.0, row as f32 / 8.0 - 1.0);
                let alpha = (1.0 - offset.length_sq()).max(0.0).powi(2) * 0.72 * intensity;
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: center + offset * radius,
                    uv,
                    color: theme::with_alpha(tint, alpha),
                });
                if row > 0 && col > 0 {
                    // The opaque video will cover these cells. Avoid shading
                    // the entire picture six extra times on every frame.
                    let p = center + offset * radius;
                    if rect
                        .shrink(12.0)
                        .contains_rect(Rect::from_min_max(p - radius / 8.0, p))
                    {
                        continue;
                    }
                    let n = base + row * 17 + col;
                    mesh.add_triangle(n - 18, n - 17, n);
                    mesh.add_triangle(n - 18, n, n - 1);
                }
            }
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

fn picture(app: &mut App, ui: &Ui, rect: Rect, _frame: &mut eframe::Frame) {
    let lights = app.service == crate::service::Service::YouTube
        && app.yt_watch_id().is_some()
        && !app.fullscreen;
    let corner = if app.fullscreen || app.yt_controls.theater && !app.yt_nav.current.shorts() {
        0
    } else {
        12
    };
    ui.painter().rect_filled(rect, corner, Color32::BLACK);
    #[cfg(feature = "mpv-hw")]
    if app.yt_hd.is_some()
        && let Some(player) = &mut app.yt_mpv
    {
        if let Some(image) = player.image(&rect, ui.painter(), _frame) {
            if lights {
                cinema_lights(ui, rect, &image, &app.yt_preferences);
            }
            image.corner_radius(corner).paint_at(ui, rect);
        }
        if player.buffering() && !app.yt_controls.paused {
            app.yt_controls
                .waiting_since
                .get_or_insert_with(|| ui.input(|i| i.time));
        } else {
            app.yt_controls.waiting_since = None;
        }
        let started = player.playback_started();
        let finished = player.take_finished();
        let position = player.time_pos();
        // Exercise the real watchdog during the isolated continuity test by
        // withholding presentation acknowledgments, while audio keeps running.
        let hide_frames = position >= 6.0 && !app.yt_controls.segmented
            && super::dev_var("YTM_BACKGROUND").is_some()
            && super::dev_var("YTM_TEST_VIDEO_RECOVERY") == Some("1");
        let serial = if hide_frames { 0 } else { player.frame_serial() };
        let stalled = app.yt_controls.progress.stalled(
            ui.input(|i| i.time), serial, position,
            started && !app.yt_controls.paused && !player.buffering(),
        );
        let truncated = finished == Some(true) && position + 5.0 < f64::from(app.yt_controls.stream_duration);
        if finished == Some(false) || stalled || truncated {
            let resume = if app.yt_controls.started && position > 0.0 { position } else { app.yt_initial_position };
            if let Some(id) = app.yt_hd.clone() {
                log::warn!("YouTube picture interrupted, stalled={stalled}, early end={truncated}");
                app.yt_recover_picture(id, resume);
            }
            return;
        }
        if started && !app.yt_controls.started {
            if app.yt_initial_position > 0.0 {
                let _ = player.seek_absolute_async(app.yt_initial_position);
            }
            app.yt_record_start();
        }
        if finished == Some(true) {
            app.yt_ended();
            return;
        }
        if !app.yt_controls.paused || !app.yt_controls.started {
            // mpv_render_update_callback requests each actual frame. This is
            // just a watchdog for the clock and slow network connections.
            super::pace::repaint_after(ui.ctx(), Duration::from_millis(120));
        }
        return;
    }
    if let Some((id, Some(player))) = &app.yt_video
        && player.failed()
    {
        let position = if app.yt_controls.started { f64::from(app.yt_clock().0) } else { app.yt_initial_position };
        app.yt_recover_picture(id.clone(), position);
        return;
    }
    if let Some((_, Some(player))) = &app.yt_video
        && let Some(frame) = player.take_due()
    {
        if let Some(texture) = &mut app.yt_frame {
            if texture.size() == frame.image.size {
                texture.set_partial([0, 0], frame.image, egui::TextureOptions::LINEAR);
            } else {
                texture.set(frame.image, egui::TextureOptions::LINEAR);
            }
        } else {
            app.yt_frame = Some(ui.ctx().load_texture(
                "yt-watch-video",
                frame.image,
                egui::TextureOptions::LINEAR,
            ));
        }
    }
    if let Some(texture) = &app.yt_frame {
        let dest = contain(rect, texture.size_vec2());
        if lights {
            cinema_lights(ui, rect, &egui::Image::new(texture), &app.yt_preferences);
        }
        egui::Image::new(texture)
            .corner_radius(corner)
            .paint_at(ui, dest);
    } else if let Some(thumb) = app
        .yt_watch
        .as_ref()
        .and_then(|w| crate::model::pick_thumb(&w.thumbs, 1280))
    {
        egui::Image::new(thumb.url.as_str())
            .corner_radius(corner)
            .paint_at(ui, contain(rect, vec2(16.0, 9.0)));
    }
    if app.yt_video.is_some() && !app.yt_controls.paused {
        super::pace::repaint_after(ui.ctx(), Duration::from_millis(16));
    }
}

fn button(ui: &Ui, rect: Rect, key: &str, name: &str, glyph: char, opacity: f32) -> bool {
    let id = ui.scope_id().with(("yt-control", key));
    let response = widgets::named(ui.interact(rect, id, Sense::click()), name)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(name);
    let hover = theme::anim_bool(
        ui.ctx(),
        id.with("hover"),
        response.hovered() || response.has_focus(),
        0.12,
    );
    let alpha = opacity.max(hover);
    let c = rect.center();
    if hover > 0.0 {
        ui.painter().circle_filled(
            c,
            rect.width() * 0.46,
            Color32::from_white_alpha((42.0 * hover) as u8),
        );
    }
    let color = theme::with_alpha(Color32::WHITE, alpha);
    match glyph {
        icon::PLAY => widgets::play_triangle(ui, c, 8.0, color),
        icon::PAUSE => widgets::pause_bars(ui, c, 10.0, color),
        _ => widgets::icon_at(ui, c, glyph, 19.0, color),
    }
    response.clicked()
}

fn track(ui: &Ui, rect: Rect, fraction: f32, opacity: f32, seeking: bool) -> (egui::Response, f32) {
    let id = ui.scope_id().with(("yt-track", seeking));
    let name = if seeking {
        crate::tr!("ui-seek")
    } else {
        crate::tr!("ui-volume")
    };
    let resp = ui
        .interact(rect, id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::slider(true, f64::from(fraction), name));
    let pointer = ui
        .input(|i| i.pointer.latest_pos())
        .unwrap_or(rect.left_center());
    let part = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    let held = resp.dragged() || resp.drag_stopped() || resp.clicked();
    let highlight = theme::anim_bool(
        ui.ctx(),
        id.with("hover"),
        resp.hovered() || held || resp.has_focus(),
        0.12,
    );
    let progress = crate::preset::active().design.filter(|_| seeking).map(|d| d.progress);
    let thickness = match progress {
        Some("fine") => 2.,
        Some("rounded") => 4.,
        _ => 3.,
    };
    let rounding = if progress == Some("square") { 0 } else { 3 };
    let line = Rect::from_center_size(rect.center(), vec2(rect.width(), thickness + 2.0 * highlight));
    let x = line.left() + line.width() * if held { part } else { fraction.clamp(0.0, 1.0) };
    let tint = if seeking {
        crate::preset::active().design.map_or(Color32::from_rgb(255, 0, 51), |d| d.colors().accent)
    } else {
        Color32::WHITE
    };
    let fg = theme::with_alpha(tint, opacity);
    ui.painter()
        .rect_filled(line, rounding, theme::with_alpha(Color32::WHITE, opacity * 0.35));
    ui.painter()
        .rect_filled(Rect::from_min_max(line.min, pos2(x, line.bottom())), rounding, fg);
    let radius = if seeking { 6.5 * highlight } else { 5.5 };
    ui.painter()
        .circle_filled(pos2(x, line.center().y), radius, fg);
    (resp, part)
}

struct SettingsAnchor {
    control: Rect,
    player: Rect,
    short: bool,
}

fn speed_menu(
    ui: &Ui,
    anchor: SettingsAnchor,
    controls: &Controls,
    opacity: f32,
    prefs: &Preferences,
    active: Option<(u32, bool, u64)>,
) -> Option<Command> {
    let SettingsAnchor { control: rect, player, short } = anchor;
    let name = crate::tr!("settings-title");
    super::dev::tour_target(ui, "gear", rect);
    let response = widgets::named(
        ui.interact(rect, ui.scope_id().with("yt-speed"), Sense::click()),
        name,
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(name);
    if short {
        ui.painter().circle_filled(
            rect.center(),
            rect.width() * 0.5,
            Color32::from_black_alpha(110),
        );
    }
    let hover = theme::anim_bool(
        ui.ctx(),
        response.id.with("hover"),
        response.hovered() || response.has_focus(),
        0.12,
    );
    ui.painter().circle_filled(
        rect.center(),
        rect.width() * 0.46,
        Color32::from_white_alpha((44.0 * hover) as u8),
    );
    widgets::icon_at(
        ui,
        rect.center(),
        if short {
            icon::ELLIPSIS_VERTICAL
        } else {
            icon::SETTINGS
        },
        19.0,
        theme::with_alpha(Color32::WHITE, opacity),
    );
    let mut command = None;
    let key = response.id.with("section");
    let now = ui.input(|i| i.time);
    if response.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(key, (0u8, 0u8, now)));
    }
    let (from, section, since) = ui
        .ctx()
        .data(|d| d.get_temp::<(u8, u8, f64)>(key).unwrap_or_default());
    let frame = egui::Frame::new()
        .fill(theme::menu_fill())
        .stroke((1.0, theme::glass(0.14)))
        .corner_radius(crate::preset::active().app.panel_radius)
        .inner_margin(7);
    widgets::menu_popup(&response)
        .align(if short {
            egui::RectAlign::BOTTOM_END
        } else {
            egui::RectAlign::TOP_END
        })
        .frame(frame)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(284.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            let rate = controls.rate;
            let mut sizes = vec![0];
            if let Some(formats) = &controls.formats {
                sizes.extend(formats.videos.iter().map(|v| v.width.min(v.height)));
            } else if !cfg!(feature = "mpv-hw") {
                sizes.extend_from_slice(&Preferences::options()[1..]);
            }
            let nav = |v: u8| {
                if super::dev::dev_var("YTM_SCRIPT").is_some() {
                    log::debug!("tour player menu {section} -> {v}");
                }
                response
                    .ctx
                    .data_mut(|d| d.insert_temp(key, (section, v, now)));
                response.ctx.request_repaint();
            };
            // Keep the menu anchored to the gear and animate its actual bounds.
            // A submenu has a header and a thin separator above the choices.
            let height = |page| match page {
                0 => {
                    if cfg!(feature = "mpv-hw") {
                        167.0
                    } else {
                        125.0
                    }
                }
                1 => 344.0,
                2 => 50.0 + 42.0 * sizes.len() as f32,
                _ => 176.0,
            };
            let t = if from == section || theme::anim_off() {
                1.0
            } else {
                theme::ease_out(((now - since) / theme::secs(0.21)).clamp(0.0, 1.0) as f32)
            };
            // Leave room for the frame and keep the toolbar clear at compact sizes.
            let room = if short { player.bottom() - rect.bottom() } else { rect.top() - player.top() };
            let limit = (room - 18.0).max(100.0);
            let h = egui::lerp(height(from).min(limit)..=height(section).min(limit), t);
            let (bounds, _) = ui.allocate_exact_size(vec2(284.0, h), Sense::hover());
            let dx = if section == 0 { -36.0 } else { 36.0 };
            let mut panel = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(section)
                    .max_rect(bounds.translate(vec2(dx * (1.0 - t), 0.0)))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            panel.set_clip_rect(ui.clip_rect().intersect(bounds));
            if t < 1.0 {
                panel.set_opacity(0.25 + 0.75 * t);
                ui.ctx().request_repaint();
            }
            let ui = &mut panel;
            let name = crate::tr!("yt-playback-speed");
            let speed = |step: i8| {
                if step == 0 {
                    crate::tr!("ui-normal").to_owned()
                } else {
                    format!("{}×", 1.0 + f32::from(step) * 0.25)
                }
            };
            let current = prefs.effective(short);
            let quality = match active {
                Some((h, _, _)) if current == 0 => format!("{} ({h}p)", crate::tr!("yt-automatic")),
                Some((h, _, _)) if h != current => format!("{h}p / {current}p"),
                _ => Preferences::label(current),
            };
            let labels = [
                crate::tr!("yt-glow"),
                name,
                crate::tr!("settings-video-quality"),
                crate::tr!("yt-audio-quality"),
            ];
            if section == 0 {
                if player_row(
                    ui,
                    labels[0],
                    "",
                    Some(icon::MONITOR_SPEAKER),
                    Some(prefs.lights),
                ) {
                    command = Some(Command::Ambient);
                }
                if player_row(ui, name, &speed(rate), Some(icon::PLAY), None) {
                    nav(1);
                }
                if player_row(ui, labels[2], &quality, Some(icon::SETTINGS), None) {
                    nav(2);
                }
                if cfg!(feature = "mpv-hw") {
                    let audio = active
                        .map(|(_, opus, kbps)| {
                            let codec = if opus { "Opus" } else { "AAC" };
                            if kbps == 0 {
                                codec.to_owned()
                            } else {
                                format!("{codec} · {kbps} kbps")
                            }
                        })
                        .unwrap_or_else(|| Preferences::audio_label(prefs.audio_quality).into());
                    if player_row(ui, labels[3], &audio, Some(icon::VOLUME_2), None) {
                        nav(3);
                    }
                }
            } else {
                if player_row(
                    ui,
                    labels[section as usize],
                    "",
                    Some(icon::CHEVRON_LEFT),
                    None,
                ) {
                    nav(0);
                }
                let (rule, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                ui.painter().hline(
                    rule.x_range(),
                    rule.center().y,
                    (1.0, Color32::from_white_alpha(32)),
                );
                let available = (bounds.bottom() - ui.next_widget_position().y).max(1.0);
                egui::ScrollArea::vertical()
                    .id_salt("yt-player-settings-choices")
                    .max_height(available)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        match section {
                            1 => {
                                for step in -2..=4 {
                                    if player_row(
                                        ui,
                                        &speed(step),
                                        "",
                                        (step == rate).then_some(icon::CHECK),
                                        None,
                                    ) {
                                        command = Some(Command::Speed(step));
                                    }
                                }
                            }
                            2 => {
                                for height in sizes {
                                    let label = if short && height == 0 {
                                        crate::tr!("yt-inherit").to_string()
                                    } else {
                                        Preferences::label(height)
                                    };
                                    let selected = if short {
                                        prefs.shorts_quality
                                    } else {
                                        prefs.quality
                                    };
                                    if player_row(
                                        ui,
                                        &label,
                                        "",
                                        (selected == height).then_some(icon::CHECK),
                                        None,
                                    ) {
                                        command = Some(Command::Quality(height));
                                    }
                                }
                            }
                            _ => {
                                for mode in 0..3 {
                                    if player_row(
                                        ui,
                                        Preferences::audio_label(mode),
                                        "",
                                        (mode == prefs.audio_quality).then_some(icon::CHECK),
                                        None,
                                    ) {
                                        command = Some(Command::Audio(mode));
                                    }
                                }
                            }
                        }
                    });
                if command.is_some() {
                    ui.close();
                }
            }
        });
    command
}

fn player_row(
    ui: &mut Ui,
    label: &str,
    value: &str,
    glyph: Option<char>,
    toggle: Option<bool>,
) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 41.0), Sense::click());
    if glyph == Some(icon::SETTINGS) {
        super::dev::tour_target(ui, "quality", r);
    } else if glyph == Some(icon::CHEVRON_LEFT) {
        super::dev::tour_target(ui, "gear-back", r);
    }
    let resp = widgets::named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() || resp.has_focus() {
        ui.painter()
            .rect_filled(r, 8, crate::preset::active().design.map_or_else(|| theme::glass(0.14), |d| d.colors().selected));
    }
    widgets::focus_ring(ui, &resp, r, 8.);
    if let Some(g) = glyph {
        widgets::icon_at(
            ui,
            r.left_center() + vec2(19.0, 0.0),
            g,
            17.0,
            theme::text(),
        );
    }
    ui.painter().text(
        r.left_center() + vec2(39.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        theme::semibold(13.0),
        theme::text(),
    );
    if let Some(on) = toggle {
        let center = r.right_center() - vec2(27.0, 0.0);
        ui.painter().rect_filled(
            Rect::from_center_size(center, vec2(34.0, 19.0)),
            10,
            if on { theme::text() } else { theme::text_dim() },
        );
        ui.painter().circle_filled(
            center + vec2(if on { 7.0 } else { -7.0 }, 0.0),
            7.0,
            theme::menu_fill(),
        );
    } else if !value.is_empty() {
        ui.painter().text(
            r.right_center() - vec2(26.0, 0.0),
            Align2::RIGHT_CENTER,
            value,
            theme::regular(12.0),
            theme::text_dim(),
        );
        widgets::icon_at(
            ui,
            r.right_center() - vec2(12.0, 0.0),
            icon::CHEVRON_RIGHT,
            16.0,
            theme::text(),
        );
    }
    resp.clicked()
}

pub(super) fn floating(app: &mut App, ctx: &egui::Context, frame: &mut eframe::Frame) {
    let width = (ctx.content_rect().width() - 48.0).clamp(180.0, 336.0);
    // Keep the web player's bottom transport usable beneath the floating video.
    let bottom = 18.0;
    #[cfg(windows)]
    let bottom = if app.service == crate::service::Service::Spotify && app.spotify_web.active() { 104.0 } else { bottom };
    egui::Area::new(egui::Id::unique("yt-floating-player"))
        .order(egui::Order::Foreground)
        .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -bottom))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::panel(1.0))
                .corner_radius(16)
                .inner_margin(6)
                .stroke((1.0, theme::glass(0.16)))
                .show(ui, |ui| {
                    ui.set_width(width);
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(width, width * 9.0 / 16.0), Sense::click());
                    picture(app, ui, rect, frame);
                    let mut restore = resp.clicked();
                    let mut action = None;
                    let corner = |dx: f32, key, label, glyph| {
                        let r = Rect::from_center_size(
                            rect.right_top() + vec2(-dx, 23.0),
                            vec2(34.0, 34.0),
                        );
                        ui.painter().circle_filled(
                            r.center(),
                            17.0,
                            Color32::from_black_alpha(172),
                        );
                        button(ui, r, key, label, glyph, 1.0)
                    };
                    if corner(23.0, "pip-close", crate::tr!("ui-close"), icon::X) {
                        pages::yt_stop(app);
                        return;
                    }
                    restore |= corner(
                        61.0,
                        "pip-expand",
                        crate::tr!("yt-return"),
                        icon::MAXIMIZE_2,
                    );
                    if ui.rect_contains_pointer(rect) || resp.has_focus() {
                        let interval = app.yt_preferences.interval();
                        let (at, total) = app.yt_clock();
                        if app.yt_preferences.pip_seek && total > 0.0 {
                            for (direction, x) in [(-1.0, -54.0), (1.0, 54.0)] {
                                let center = rect.center() + vec2(x, 0.0);
                                let target = Rect::from_center_size(center, vec2(50.0, 50.0));
                                let resp = ui.interact(
                                    target,
                                    ui.scope_id().with(("jump", x as i32)),
                                    Sense::click(),
                                );
                                ui.painter().circle_filled(
                                    center,
                                    24.0,
                                    Color32::from_black_alpha(if resp.hovered() {
                                        224
                                    } else {
                                        160
                                    }),
                                );
                                let label = format!("{:+} s", direction * interval);
                                ui.painter().text(
                                    center,
                                    Align2::CENTER_CENTER,
                                    &label,
                                    theme::semibold(14.0),
                                    Color32::WHITE,
                                );
                                if widgets::named(resp, &label).clicked() {
                                    action = Some(Command::Skip(direction * interval));
                                }
                            }
                            let bar = Rect::from_center_size(
                                rect.center_bottom() - vec2(0.0, 11.0),
                                vec2(width - 24.0, 16.0),
                            );
                            let (s, f) = track(ui, bar, at / total, 1.0, true);
                            if s.clicked() || s.drag_stopped() {
                                action = Some(Command::Fraction(f));
                            }
                        }
                        if app.yt_preferences.pip_next
                            && !app.yt_floating_short
                            && app.yt_watch.as_ref().is_some_and(|w| !w.up_next.is_empty())
                            && corner(99.0, "pip-next", crate::tr!("ui-next"), icon::SKIP_FORWARD)
                        {
                            action = Some(Command::Next);
                        }
                    }
                    if let Some(cmd) = action {
                        restore = false;
                        if cmd == Command::Next {
                            app.yt_restore();
                        }
                        app.yt_command(ctx, cmd);
                    }
                    ui.horizontal(|ui| {
                        let (symbol, label) = if app.yt_controls.paused {
                            (icon::PLAY, crate::tr!("ui-play"))
                        } else {
                            (icon::PAUSE, crate::tr!("ui-pause"))
                        };
                        if widgets::icon_button(ui, symbol, 18.0, label, false).clicked() {
                            app.yt_pause(!app.yt_controls.paused);
                        }
                        let (at, total) = app.yt_clock();
                        let end = if total > 0.0 {
                            fmt_time(total as u32)
                        } else {
                            "--:--".into()
                        };
                        let time = format!("{} / {}", fmt_time(at as u32), end);
                        ui.add(
                            egui::Label::new(egui::RichText::new(time).font(theme::regular(13.0)))
                                .truncate(),
                        );
                    });
                    if restore {
                        app.yt_restore();
                    }
                });
        });
}

/// An indeterminate accent above the transport. Never represent this as buffered time.
pub(super) fn loading_line(ui: &Ui, rect: Rect) {
    let width = (rect.width() * 0.28).min(152.0);
    let y = rect.center().y + 16.0;
    let line = Rect::from_center_size(pos2(rect.center().x, y), vec2(width, 3.0));
    ui.painter().rect_filled(line, 2, Color32::from_white_alpha(55));
    let offset = if theme::anim_off() {
        0.0
    } else {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        ui.input(|i| (i.time * 4.0).sin() as f32) * width * 0.32
    };
    let mark = Rect::from_center_size(line.center() + vec2(offset, 0.), vec2(width * 0.36, 3.));
    let accent = crate::preset::active().design.map_or(Color32::WHITE, |d| d.colors().accent);
    ui.painter().rect_filled(mark, 2, accent);
}

pub(super) fn show(app: &mut App, ui: &mut Ui, frame: &mut eframe::Frame, rect: Rect) {
    let (moving, amount) = super::window_motion::player(ui.ctx(), rect, app.fullscreen);
    if amount > 0. && amount < 1. {
        let screen = ui.ctx().content_rect();
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("expanding-video"));
        let mut overlay = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(screen));
        overlay.set_clip_rect(screen);
        overlay.painter().rect_filled(screen, 0, Color32::from_black_alpha((amount * 255.) as u8));
        picture(app, &overlay, moving, frame);
        app.full_rate_frame = true;
        ui.ctx().request_repaint();
        return;
    }
    picture(app, ui, rect, frame);
    if let Some(since) = app.yt_load_started {
        if app.yt_controls.started && (app.yt_video.is_none() || app.yt_frame.is_some()) {
            log::debug!(
                "YouTube playback ready after {} ms",
                since.elapsed().as_millis()
            );
            app.yt_load_started = None;
        } else if since.elapsed().as_secs() >= 15 && !app.yt_controls.paused {
            app.yt_requests.cancel_slot(crate::yt::Slot::Stream);
            pages::yt_stop(app);
            app.yt_load_started = None;
            app.yt_failed = Some(crate::tr!("yt-timeout").into());
            return;
        } else if since.elapsed().as_secs() >= 3 {
            ui.painter().text(
                rect.center() + vec2(0.0, 42.0),
                Align2::CENTER_CENTER,
                crate::tr!("yt-buffering"),
                theme::semibold(14.0),
                Color32::WHITE,
            );
        }
    }
    let (position, duration) = app.yt_clock();
    let active = app.yt_active();
    let paused = !active || app.yt_controls.paused;
    let label = if paused {
        crate::tr!("ui-play")
    } else {
        crate::tr!("ui-pause")
    };
    let (now, pointer, moved) = ui.input(|i| {
        (
            i.time,
            i.pointer.hover_pos(),
            i.pointer.delta() != egui::Vec2::ZERO,
        )
    });
    let hovered = pointer.is_some_and(|p| rect.contains(p) && ui.clip_rect().contains(p));
    let short = app.yt_nav.current.shorts() && !app.fullscreen;
    let near_controls = hovered
        && pointer.is_some_and(|p| p.y > rect.bottom() - 68.0 || short && p.y < rect.top() + 70.0);
    let state = &mut app.yt_controls;
    if hovered && moved || state.last_active == 0.0 {
        state.last_active = now;
    }
    let visible = short
        || paused
        || near_controls
        || state.drag.is_some()
        || now - state.last_active < 2.35
        || egui::Popup::is_any_open(ui.ctx());
    let alpha = theme::anim_bool(ui.ctx(), "yt-controls", visible, 0.18);
    let mut surface = rect;
    if alpha > 0.01 {
        if short {
            surface.min.y += 66.0;
            surface.max.y -= 16.0;
        } else {
            surface.max.y -= 62.0;
        }
    }
    let screen = widgets::named(
        ui.interact(surface, ui.scope_id().with("yt-screen"), Sense::click()),
        label,
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut command = state
        .screen
        .input(now, screen.clicked(), screen.double_clicked());
    if let Some(deadline) = state.screen.deadline {
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64((deadline - now).max(0.0)));
    }

    if let Some((start, glyph)) = state.flash {
        let t = ((now - start) / theme::secs(0.48).max(0.001)) as f32;
        if t < 1.0 {
            let r = 32.0 + 18.0 * t;
            let fade = 1.0 - t;
            ui.painter().circle_filled(
                rect.center(),
                r,
                Color32::from_black_alpha((165.0 * fade) as u8),
            );
            let color = theme::with_alpha(Color32::WHITE, fade);
            if glyph == icon::PLAY {
                widgets::play_triangle(ui, rect.center(), r * 0.38, color);
            } else {
                widgets::pause_bars(ui, rect.center(), r * 0.42, color);
            }
            ui.ctx().request_repaint();
        } else {
            state.flash = None;
        }
    } else if !active {
        ui.painter()
            .circle_filled(rect.center(), 32.0, Color32::from_black_alpha(160));
        widgets::play_triangle(ui, rect.center(), 13.0, Color32::WHITE);
    } else if !paused
        && (!state.started || state.waiting_since.is_some_and(|start| now - start > 0.16))
    {
        loading_line(ui, rect);
    }
    if short {
        let radius = ((rect.width() - 52.0) / 8.0).clamp(12.0, 24.0);
        let y = rect.top() + 14.0 + radius;
        let x = rect.left() + 14.0 + radius;
        let volume = app.audio.own_volume();
        let (sound, sound_label) = if volume == 0.0 {
            (icon::VOLUME_X, crate::tr!("ui-unmute"))
        } else {
            (icon::VOLUME_2, crate::tr!("ui-mute"))
        };
        for (at, key, name, glyph, action) in [
            (
                x,
                "play",
                label,
                if paused { icon::PLAY } else { icon::PAUSE },
                Command::Toggle,
            ),
            (
                x + 2.0 * radius + 8.0,
                "mute",
                sound_label,
                sound,
                Command::Mute,
            ),
            (
                rect.right() - 14.0 - radius,
                "fullscreen",
                crate::tr!("player-full-screen"),
                icon::EXPAND,
                Command::Fullscreen,
            ),
        ] {
            let r = Rect::from_center_size(pos2(at, y), vec2(2.0 * radius, 2.0 * radius));
            ui.painter()
                .circle_filled(r.center(), radius, Color32::from_black_alpha(110));
            if button(ui, r, key, name, glyph, 1.0) {
                command = Some(action);
            }
        }
        if rect.width() >= 152.0 {
            let center = pos2(rect.right() - 22.0 - 3.0 * radius, y);
            let menu = Rect::from_center_size(center, vec2(radius * 2.0, radius * 2.0));
            command = speed_menu(
                ui,
                SettingsAnchor { control: menu, player: rect, short: true },
                state,
                1.0,
                &app.yt_preferences,
                app.yt_resolution,
            )
            .or(command);
        }
        if duration > 0.0 {
            let line = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 3.0),
                vec2((rect.width() - 16.0).max(1.0), 18.0),
            );
            let (response, part) = track(ui, line, position / duration, 1.0, true);
            if response.clicked() || response.drag_stopped() {
                command = Some(Command::Fraction(part));
            }
        }
    } else if alpha > 0.01 {
        super::shell::smooth_vgradient(
            ui.painter(),
            rect.with_min_y((rect.bottom() - 105.0).max(rect.top())),
            Color32::TRANSPARENT,
            Color32::from_black_alpha((200.0 * alpha) as u8),
        );
        let y = rect.bottom() - 25.0;
        let at = |x| Rect::from_center_size(pos2(x, y), vec2(38.0, 38.0));
        let left = rect.left() + 29.0;
        let right = rect.right() - 29.0;
        let wide = rect.width() > 550.0;
        let mut x = left;
        if button(
            ui,
            at(x),
            "play",
            label,
            if paused { icon::PLAY } else { icon::PAUSE },
            alpha,
        ) {
            command = Some(Command::Toggle);
        }
        if wide && app.yt_watch.as_ref().is_some_and(|w| !w.up_next.is_empty()) {
            x += 40.0;
            if button(
                ui,
                at(x),
                "next",
                crate::tr!("ui-next"),
                icon::SKIP_FORWARD,
                alpha,
            ) {
                command = Some(Command::Next);
            }
        }
        x += 40.0;
        let volume = app.audio.own_volume();
        let (sound, sound_label) = if volume <= 0.0 {
            (icon::VOLUME_X, crate::tr!("ui-unmute"))
        } else {
            (
                if volume < 0.5 {
                    icon::VOLUME_1
                } else {
                    icon::VOLUME_2
                },
                crate::tr!("ui-mute"),
            )
        };
        if button(ui, at(x), "mute", sound_label, sound, alpha) {
            command = Some(Command::Mute);
        }
        if wide {
            let slider = Rect::from_center_size(pos2(x + 59.0, y), vec2(68.0, 30.0));
            let (response, part) = track(ui, slider, volume, alpha, false);
            if response.clicked() || response.dragged() || response.drag_stopped() {
                command = Some(Command::Volume(part));
            }
            x += 84.0;
        }

        let line = Rect::from_center_size(
            pos2(rect.center().x, rect.bottom() - 51.0),
            vec2(rect.width() - 30.0, 19.0),
        );
        if duration > 0.0 {
            let (response, part) = track(ui, line, position / duration, alpha, true);
            if response.dragged() {
                state.drag = Some(part);
            }
            if response.drag_stopped() || response.clicked() {
                command = Some(Command::Fraction(part));
                state.drag = None;
            }
            if response.hovered() || response.dragged() {
                let p = pos2(
                    (line.left() + line.width() * part)
                        .clamp(line.left() + 32.0, line.right() - 32.0),
                    line.top() - 18.0,
                );
                ui.painter().rect_filled(
                    Rect::from_center_size(p, vec2(70.0, 26.0)),
                    6,
                    Color32::from_black_alpha(210),
                );
                ui.painter().text(
                    p,
                    Align2::CENTER_CENTER,
                    fmt_time((part * duration) as u32),
                    theme::semibold(13.0),
                    Color32::WHITE,
                );
            }
            let pos = state.drag.map_or(position, |f| f * duration);
            let elapsed = if state.remaining {
                format!("-{}", fmt_time((duration - pos) as u32))
            } else {
                fmt_time(pos as u32)
            };
            let time = format!("{} / {}", elapsed, fmt_time(duration as u32));
            let time_rect = ui.painter().text(
                pos2(x + 25.0, y),
                Align2::LEFT_CENTER,
                &time,
                theme::regular(13.0),
                theme::with_alpha(Color32::WHITE, alpha),
            );
            if widgets::named(
                ui.interact(time_rect, ui.scope_id().with("yt-time"), Sense::click()),
                &time,
            )
            .clicked()
            {
                state.remaining = !state.remaining;
            }
        } else {
            ui.painter().rect_filled(
                Rect::from_center_size(line.center(), vec2(line.width(), 3.0)),
                2,
                theme::with_alpha(Color32::WHITE, alpha * 0.38),
            );
            ui.painter().text(
                pos2(x + 25.0, y),
                Align2::LEFT_CENTER,
                format!("{} / --:--", fmt_time(position as u32)),
                theme::regular(13.0),
                theme::with_alpha(Color32::WHITE, alpha),
            );
        }
        if wide && app.yt_watch.as_ref().is_some_and(|w| !w.up_next.is_empty()) {
            let center = pos2(right - if app.fullscreen { 90.0 } else { 132.0 }, y);
            let name = if app.yt_autoplay {
                crate::tr!("yt-autoplay-on")
            } else {
                crate::tr!("yt-autoplay-off")
            };
            let resp = widgets::named(
                ui.interact(
                    Rect::from_center_size(center, vec2(46.0, 36.0)),
                    ui.scope_id().with("yt-auto"),
                    Sense::click(),
                ),
                name,
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(name);
            let toggle = theme::anim_bool(ui.ctx(), "yt-auto-on", app.yt_autoplay, 0.14);
            ui.painter().rect_filled(
                Rect::from_center_size(center, vec2(34.0, 14.0)),
                7,
                theme::with_alpha(Color32::GRAY, alpha),
            );
            let knob = center + vec2(17.0 * toggle - 8.5, 0.0);
            ui.painter()
                .circle_filled(knob, 10.0, theme::with_alpha(Color32::WHITE, alpha));
            let ink = theme::with_alpha(Color32::BLACK, alpha);
            if app.yt_autoplay {
                widgets::play_triangle(ui, knob, 4.5, ink);
            } else {
                widgets::pause_bars(ui, knob, 5.0, ink);
            }
            if resp.clicked() {
                command = Some(Command::Autoplay);
            }
        }
        if rect.width() > 370.0 {
            let settings = at(right - if app.fullscreen { 42.0 } else { 84.0 });
            command = speed_menu(
                ui,
                SettingsAnchor { control: settings, player: rect, short: false },
                state,
                alpha,
                &app.yt_preferences,
                app.yt_resolution,
            )
            .or(command);
        }
        if !app.fullscreen && rect.width() > 370.0 {
            let r = at(right - 42.0);
            let name = if state.theater {
                crate::tr!("yt-default-view")
            } else {
                crate::tr!("yt-theater")
            };
            let resp = widgets::named(
                ui.interact(r, ui.scope_id().with("yt-theater"), Sense::click()),
                name,
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(name);
            let size = if state.theater {
                vec2(18.0, 15.0)
            } else {
                vec2(22.0, 14.0)
            };
            ui.painter().rect_stroke(
                Rect::from_center_size(r.center(), size),
                2,
                (2.0, theme::with_alpha(Color32::WHITE, alpha)),
                egui::StrokeKind::Inside,
            );
            if resp.clicked() {
                command = Some(Command::Theater);
            }
        }
        let (glyph, name) = if app.fullscreen {
            (icon::SHRINK, crate::tr!("player-exit-full-screen"))
        } else {
            (icon::EXPAND, crate::tr!("player-full-screen"))
        };
        if button(ui, at(right), "fullscreen", name, glyph, alpha) {
            command = Some(Command::Fullscreen);
        }
    }
    if let Some(command) = command {
        app.yt_command(ui.ctx(), command);
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "mpv-hw")]
    #[test]
    fn advancing_audio_cannot_hide_a_stuck_video() {
        let mut check = super::PictureProgress::default();
        assert!(!check.stalled(0.0, 1, 0.0, true));
        assert!(!check.stalled(2.0, 1, 2.0, true));
        assert!(!check.stalled(4.0, 2, 4.0, true));
        assert!(!check.stalled(4.1, 2, 4.1, true));
        assert!(check.stalled(7.2, 2, 7.2, true));
        assert!(!check.stalled(8.0, 2, 8.0, false));
        assert!(!check.stalled(12.0, 2, 8.0, true));
        assert!(!check.stalled(17.0, 2, 8.0, true));
        assert!(!check.stalled(19.0, 2, 1.0, true));
    }

    use super::*;

    #[test]
    fn shorts_inherit_or_override_the_video_limit() {
        let mut p = Preferences::default();
        assert_eq!(p.limit(true), 1080);
        p.quality = 720;
        assert_eq!(p.limit(true), 720);
        p.shorts_quality = 480;
        assert_eq!(p.limit(true), 480);
        assert_eq!(p.limit(false), 720);
        assert_eq!(p.interval(), 10.0);
        p.seek = 15;
        assert_eq!(p.interval(), 15.0);
    }

    #[test]
    fn video_speed_steps_are_bounded_and_survive_reopening_the_player() {
        let mut player = Controls::default();
        assert_eq!(player.speed(), 1.0);
        player.rate = player.adjusted(1);
        player.reset();
        assert_eq!(player.speed(), 1.25);
        player.rate = player.adjusted(-10);
        assert_eq!(player.speed(), 0.5);
        player.rate = player.adjusted(10);
        assert_eq!(player.speed(), 2.0);
    }

    #[test]
    fn play_surface_button_and_keyboard_have_one_toggle() {
        for key in [Key::K, Key::Space] {
            assert_eq!(shortcut(key, false, false), Some(Command::Toggle));
            assert_eq!(shortcut(key, true, false), None);
            assert_eq!(shortcut(key, false, true), None);
        }
        let mut screen = Surface::default();
        assert_eq!(screen.input(0.0, true, false), None);
        assert_eq!(screen.input(0.4, false, false), Some(Command::Toggle));
        assert_eq!(screen.input(0.6, false, false), None);
    }

    #[test]
    fn double_click_only_toggles_fullscreen() {
        let mut screen = Surface::default();
        assert_eq!(screen.input(4.0, true, false), None);
        assert_eq!(screen.input(4.12, true, true), Some(Command::Fullscreen));
        assert_eq!(screen.input(5.0, false, false), None);
    }

    #[test]
    fn seeking_clamps_and_volume_arrows_can_repeat() {
        assert_eq!(shortcut(Key::J, false, false), Some(Command::Skip(-10.0)));
        assert_eq!(shortcut(Key::L, false, false), Some(Command::Skip(10.0)));
        assert_eq!(
            shortcut(Key::ArrowRight, true, false),
            Some(Command::Skip(5.0))
        );
        assert_eq!(
            shortcut(Key::ArrowUp, true, false),
            Some(Command::Louder(0.05))
        );
        assert_eq!(Command::Skip(-10.0).target(4.0, 100.0), Some(0.0));
        assert_eq!(Command::Skip(5.0).target(98.0, 100.0), Some(100.0));
        assert_eq!(
            shortcut(Key::Num4, false, false)
                .unwrap()
                .target(1.0, 240.0),
            Some(96.0)
        );
        assert_eq!(Command::Skip(10.0).target(0.0, 0.0), None);
    }

    #[test]
    fn portrait_video_is_letterboxed_instead_of_stretched() {
        let frame = Rect::from_min_size(pos2(50.0, 100.0), vec2(640.0, 360.0));
        let tall = contain(frame, vec2(900.0, 1600.0));
        assert_eq!(tall.size(), vec2(202.5, 360.0));
        assert_eq!(tall.center(), frame.center());
    }
}
