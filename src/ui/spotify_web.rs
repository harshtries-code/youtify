//! The Spotify tab owns one WebView2 child of the existing eframe window.
//! WebView2 handles sign-in. The dock uses only Media Session display metadata.
use super::{App, Page, shell, spotify, titlebar, widgets};
use crate::{
    service::Service,
    theme::{self, icon},
};
use egui::{Rect, Ui, pos2, vec2};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use webview2_com::{
    ContentLoadingEventHandler, DOMContentLoadedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED, ICoreWebView2_2, ICoreWebView2_8,
    },
    NavigationCompletedEventHandler, ProcessFailedEventHandler,
};
use windows::core::{BOOL, Interface};
mod host;

pub(super) const HOME: &str = "https://open.spotify.com/";
pub(super) const LIBRARY: &str = "https://open.spotify.com/collection";
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
const CONTENT_WAIT: Duration = Duration::from_secs(12);

fn allowed(input: &str) -> bool {
    url::Url::parse(input).is_ok_and(|url| {
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && matches!(
                url.host_str(),
                Some("open.spotify.com" | "accounts.spotify.com" | "www.spotify.com")
            )
    })
}

// WebView2 invokes these callbacks on the window thread. Never hold a reference
// to App or the child across a callback, including during window destruction.
#[derive(Default)]
struct Events {
    audible: Cell<bool>,
    metadata: std::cell::RefCell<Option<[String; 2]>>,
    reading_track: Cell<bool>,
    transport_failed: Cell<bool>,
    failed: Cell<bool>,
    blocked: Cell<bool>,
    loading: Cell<bool>,
    navigation: Cell<u64>,
    receiving: Cell<bool>,
    document_ready: Cell<bool>,
    content_ready: Cell<bool>,
    controls_ready: Cell<bool>,
    checking: Cell<bool>,
    next_check: Cell<Option<Instant>>,
    history: Cell<(bool, bool)>,
}

impl Events {
    fn can_probe(&self) -> bool {
        self.receiving.get() || self.document_ready.get() || !self.loading.get()
    }

    fn deadline(&self) -> Duration {
        // A response has arrived but parser-blocking assets can still be slow.
        if self.receiving.get() {
            LOAD_TIMEOUT * 2
        } else {
            LOAD_TIMEOUT
        }
    }

    fn ready(&self, elapsed: Duration) -> bool {
        self.content_ready.get()
            || (elapsed >= CONTENT_WAIT
                && self.controls_ready.get()
                && (self.document_ready.get() || !self.loading.get()))
    }
}

// A hidden WebView2 controller throttles page startup. During first load,
// render the document but leave its native parent behind the skeleton.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Presentation {
    Hidden,
    Preparing,
    Shown,
}

struct Child {
    view: host::View,
    sleep_at: Option<Instant>,
    events: Rc<Events>,
    presentation: Presentation,
    bounds: wry::Rect,
    cutout: Option<[i32; 4]>,
    zoom: f64,
    muted: bool,
}

impl Child {
    // The sidebar can render long before the center. Only check presence,
    // never read the text or account data on the page.
    fn check_content(&self, ctx: &egui::Context) {
        let e = &self.events;
        if e.checking.get() || e.content_ready.get() || !e.can_probe() {
            return;
        }
        if let Some(wait) = e
            .next_check
            .get()
            .and_then(|at| at.checked_duration_since(Instant::now()))
        {
            ctx.request_repaint_after(wait);
            return;
        }
        e.checking.set(true);
        if self.view.check_content(e, ctx).is_err() {
            e.checking.set(false);
            // An early ExecuteScript can fail while the document is changing.
            // Keep the placeholder until a later probe or the parsed DOM.
            e.next_check
                .set(Some(Instant::now() + Duration::from_millis(500)));
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    fn new(
        view: host::View,
        ctx: &egui::Context,
        bounds: wry::Rect,
        url: &str,
    ) -> windows::core::Result<Self> {
        let events = Rc::new(Events::default());
        events.loading.set(true);
        view.configure(&events, ctx)?;
        view.resize(bounds, 1.)?;
        let core = &view.core;
        let (audio, repaint) = (events.clone(), ctx.clone());
        let (process, wake) = (events.clone(), ctx.clone());
        let (load, redraw) = (events.clone(), ctx.clone());
        let (dom, paint) = (events.clone(), ctx.clone());
        // SAFETY: registration and notifications stay on the creating STA.
        // WebView2 owns the handlers and each closure only retains its signals.
        unsafe {
            let mut token = 0;
            let (response, refresh) = (events.clone(), ctx.clone());
            core.add_ContentLoading(
                &ContentLoadingEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut error = BOOL::default();
                        args.IsErrorPage(&mut error)?;
                        response.receiving.set(!error.as_bool());
                        refresh.request_repaint();
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            // NavigationCompleted can wait for every image and subframe.
            // Allow the alternate controls once the main document is parsed.
            core.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(
                &DOMContentLoadedEventHandler::create(Box::new(move |sender, _| {
                    if let Some(core) = sender {
                        host::install_scroll(&core);
                    }
                    dom.document_ready.set(true);
                    paint.request_repaint();
                    Ok(())
                })),
                &mut token,
            )?;
            core.cast::<ICoreWebView2_8>()?
                .add_IsDocumentPlayingAudioChanged(
                    &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(
                        move |sender, _| {
                            if let Some(sender) = sender {
                                let mut playing = BOOL::default();
                                sender
                                    .cast::<ICoreWebView2_8>()?
                                    .IsDocumentPlayingAudio(&mut playing)?;
                                audio.audible.set(playing.as_bool());
                                repaint.request_repaint();
                            }
                            Ok(())
                        },
                    )),
                    &mut token,
                )?;
            core.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut kind = Default::default();
                        args.ProcessFailedKind(&mut kind)?;
                        if matches!(
                            kind,
                            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                                | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                        ) {
                            process.failed.set(true);
                            wake.request_repaint();
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            core.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    load.loading.set(false);
                    if let Some(args) = args {
                        let mut success = BOOL::default();
                        args.IsSuccess(&mut success)?;
                        if !success.as_bool() {
                            let mut reason = Default::default();
                            args.WebErrorStatus(&mut reason)?;
                            if reason != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                                load.failed.set(true);
                            }
                        }
                    }
                    redraw.request_repaint();
                    Ok(())
                })),
                &mut token,
            )?;
        }
        view.load_url(url)?;
        Ok(Self {
            sleep_at: None,
            view,
            events,
            presentation: Presentation::Hidden,
            bounds,
            cutout: None,
            zoom: 1.,
            muted: false,
        })
    }

    fn set_presentation(&mut self, state: Presentation) {
        if state == self.presentation {
            return;
        }
        if self.view.set_presentation(state).is_err() {
            self.events.failed.set(true);
            return;
        }
        let previous = std::mem::replace(&mut self.presentation, state);
        if state == Presentation::Hidden {
            self.sleep_at = Some(Instant::now() + Duration::from_secs(15));
        } else if previous == Presentation::Hidden && self.sleep_at.take().is_none() {
            self.view.low_memory(false);
        }
        let show = state == Presentation::Shown;
        if show != (previous == Presentation::Shown)
            && super::dev::dev_var("YTM_BACKGROUND").is_some()
        {
            log::info!("Spotify child visible={show}");
        }
    }

    fn mute(&mut self, muted: bool) {
        // SAFETY: the control belongs to this GUI thread.
        let result = unsafe {
            self.view
                .core
                .cast::<ICoreWebView2_8>()
                .and_then(|core| core.SetIsMuted(muted))
        };
        if result.is_ok() {
            self.muted = muted;
        } else {
            self.events.failed.set(true);
        }
    }

    fn layout(
        &mut self,
        bounds: wry::Rect,
        zoom: f64,
        cutout: Option<[i32; 4]>,
    ) -> windows::core::Result<()> {
        if self.bounds != bounds || self.zoom != zoom {
            self.view.resize(bounds, zoom)?;
            self.zoom = zoom;
            self.bounds = bounds;
            if self.cutout.is_some() {
                self.clip(cutout);
                self.cutout = cutout;
            }
        }
        if self.cutout != cutout {
            self.clip(cutout);
            self.cutout = cutout;
        }
        self.set_presentation(Presentation::Shown);
        Ok(())
    }

    // A native child always paints above egui. Cut out just the floating
    // video, so its controls also receive pointer events in the parent.
    fn clip(&self, cutout: Option<[i32; 4]>) {
        use windows::Win32::Graphics::Gdi::{
            CombineRgn, CreateRectRgn, DeleteObject, RGN_DIFF, SetWindowRgn,
        };
        let hwnd = self.view.hwnd();
        // SAFETY: hwnd is borrowed from the live child. Windows takes ownership
        // of the resulting region only after a successful SetWindowRgn.
        unsafe {
            let Some([x, y, right, bottom]) = cutout else {
                SetWindowRgn(hwnd, None, true);
                return;
            };
            let size = self.bounds.size.to_physical::<i32>(1.);
            let full = CreateRectRgn(0, 0, size.width, size.height);
            let hole = CreateRectRgn(x, y, right, bottom);
            let ok = CombineRgn(Some(full), Some(full), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
            if ok.0 == 0 || SetWindowRgn(hwnd, Some(full), true) == 0 {
                let _ = DeleteObject(full.into());
            }
        }
    }
}

// Hidden controllers throttle their documents. Time on another tab or
// behind a dialog must not exhaust either startup deadline.
struct Opening {
    running_since: Option<Instant>,
    spent: Duration,
}

impl Opening {
    fn start(now: Instant) -> Self {
        Self {
            running_since: Some(now),
            spent: Duration::ZERO,
        }
    }

    fn pause(&mut self, now: Instant) {
        if let Some(since) = self.running_since.take() {
            self.spent += now.saturating_duration_since(since);
        }
    }

    fn resume(&mut self, now: Instant) -> Duration {
        self.spent + now.saturating_duration_since(*self.running_since.get_or_insert(now))
    }
}

#[derive(Default)]
pub(super) struct Player {
    child: Option<Child>,
    startup: Option<host::Startup>,
    tools: bool,
    failed: bool,
    pending: Option<String>,
    opening: Option<Opening>,
    returning: Option<Instant>,
    last_audio: (bool, bool),
    owner: bool,
    next_track: Option<Instant>,
    panel: Option<Rect>,
    restore_zoom: f32,
    dock: Option<Rect>,
    notice: Option<Instant>,
    capture: Option<(wry::Rect, Instant)>,
}

impl Player {
    pub(super) fn reserve(&mut self, right: f32, room: f32) -> f32 {
        let width = match room {
            n if n >= 194. => (n - 12.).min(264.),
            n if n >= 86. => 74.,
            n if n >= 46. => 34.,
            _ => return 0.,
        };
        let y = f32::from(titlebar::top_margin(14, 42.)) + 21.;
        self.dock = Some(Rect::from_min_size(
            pos2(right - width, y - 18.),
            vec2(width, 36.),
        ));
        width + 12.
    }

    pub(super) fn owns_audio(&self) -> bool {
        self.owner && self.child.is_some()
    }

    pub(super) fn playing(&self) -> bool {
        self.child
            .as_ref()
            .is_some_and(|c| !c.muted && c.events.audible.get())
    }

    pub(super) fn with_track<R>(&self, f: impl FnOnce(&str, &str) -> R) -> R {
        if let Some(child) = &self.child
            && let Some([title, artist]) = child.events.metadata.borrow().as_ref()
        {
            return f(title, artist);
        }
        f(Service::Spotify.label(), "")
    }

    pub(super) fn control(&self, ctx: &egui::Context, event: &souvlaki::MediaControlEvent) -> bool {
        use souvlaki::MediaControlEvent as E;
        if !self.owns_audio() {
            return false;
        }
        if super::dev::isolated_fixture("YTM_TEST_SPOTIFY_DOCK") {
            return true;
        }
        let playing = self.playing();
        let action = match event {
            E::Play if playing => return true,
            E::Stop | E::Pause if !playing => return true,
            E::Play | E::Toggle | E::Pause | E::Stop => Transport::Toggle,
            E::Next => Transport::Next,
            E::Previous => Transport::Previous,
            E::Seek(_)
            | E::SeekBy(..)
            | E::SetPosition(_)
            | E::SetShuffle(_)
            | E::SetLoopStatus(_)
            | E::SetVolume(_) => return true,
            _ => return false,
        };
        if let Some(c) = &self.child {
            c.view.transport(&c.events, ctx, action);
        }
        true
    }

    pub(super) fn active(&self) -> bool {
        !self.tools
    }

    pub(super) fn loading(&self) -> bool {
        self.startup.is_some()
            || self
                .child
                .as_ref()
                .is_some_and(|child| child.events.loading.get())
    }

    pub(super) fn show_tools(&mut self) {
        self.tools = true;
        self.hide();
    }

    pub(super) fn return_to_player(&mut self) {
        self.tools = false;
    }

    pub(super) fn hide(&mut self) {
        self.panel = None;
        if let Some(timer) = &mut self.opening {
            timer.pause(Instant::now());
        }
        if let Some(child) = self.child.as_mut() {
            child.set_presentation(Presentation::Hidden);
        }
    }

    pub(super) fn enter(&mut self) {
        if self.child.is_some() && self.opening.is_none() {
            self.returning = Some(Instant::now());
        }
    }

    pub(super) fn leave(&mut self) {
        self.returning = None;
        self.hide();
        self.tools = false;
    }

    pub(super) fn step(&self, forward: bool) {
        if let Some(c) = &self.child {
            c.view.step(forward);
        }
    }

    pub(super) fn refresh(&mut self) {
        if let Some(child) = &self.child {
            if child.view.reload().is_err() {
                child.events.failed.set(true);
            } else if self.opening.is_some() {
                self.opening = Some(Opening::start(Instant::now()));
            }
        } else {
            self.failed = false;
        }
    }

    pub(super) fn navigate(&mut self, url: &str) {
        if !allowed(url) {
            return;
        }
        self.tools = false;
        self.failed = false;
        if let Some(child) = &self.child {
            if child.view.load_url(url).is_err() {
                child.events.failed.set(true);
            }
        } else {
            self.pending = Some(url.to_owned());
        }
    }

    fn fail(&mut self) {
        self.child = None;
        self.startup = None;
        self.failed = true;
        self.opening = None;
        self.returning = None;
        self.last_audio = (false, false);
        self.owner = false;
        self.next_track = None;
    }
}

#[derive(Clone, Copy)]
enum Transport {
    Toggle,
    Next,
    Previous,
}

// A service switch alone never takes audio. Only a new playback edge does.
#[derive(Debug, PartialEq)]
enum Handoff {
    Keep,
    Native,
    Web,
}

fn handoff(previous: (bool, bool), now: (bool, bool)) -> Handoff {
    match now {
        (true, true) if !previous.1 => Handoff::Web,
        (true, true) if !previous.0 => Handoff::Native,
        _ => Handoff::Keep,
    }
}

fn web_owner(was_web: bool, previous: (bool, bool), now: (bool, bool)) -> bool {
    match handoff(previous, now) {
        Handoff::Native => false,
        Handoff::Web => true,
        Handoff::Keep if now.1 && !now.0 => true,
        Handoff::Keep if now.0 && !now.1 => false,
        Handoff::Keep => was_web,
    }
}

fn pause_native(app: &mut App) {
    if app.yt_active() {
        app.yt_pause(true);
    } else {
        app.audio.send(crate::audio::AudioCmd::Pause);
    }
}

pub(super) fn sync_audio(app: &mut App, ctx: &egui::Context) {
    let native = if app.yt_active() {
        app.yt_controls.started && !app.yt_controls.paused
    } else {
        app.playing()
    };
    if app
        .spotify_web
        .child
        .as_ref()
        .is_some_and(|c| c.events.transport_failed.replace(false))
    {
        app.toast(crate::tr!("sp-web-control-unavailable"));
    }
    let player = &mut app.spotify_web;
    let Some(child) = player.child.as_mut() else {
        return;
    };
    if child.events.failed.get() {
        player.fail();
        return;
    }
    // Muted, disposable UI tests exercise the dock without a Spotify account,
    // playback, or any action against the site.
    let fixture = super::dev::isolated_fixture("YTM_TEST_SPOTIFY_DOCK");
    if fixture && (!child.events.audible.get() || child.events.metadata.borrow().is_none()) {
        child.events.audible.set(true);
        child.events.metadata.replace(Some([
            "An unusually long display title to exercise truncation".into(),
            "Test artist".into(),
        ]));
    }
    let playing = child.events.audible.get();
    if !playing && let Some(at) = child.sleep_at {
        if let Some(wait) = at.checked_duration_since(Instant::now()) {
            ctx.request_repaint_after(wait);
        } else {
            child.view.low_memory(true);
            child.sleep_at = None;
        }
    }
    if !playing && child.muted {
        child.mute(false);
    }
    let now = (native, playing && !child.muted);
    let action = handoff(player.last_audio, now);
    // Retain the last owner through a pause or a brief gap between tracks.
    // A queue entry is resumable state, not evidence that it owns the dock.
    player.owner = web_owner(player.owner, player.last_audio, now);
    if player.owner && now.1 && !fixture {
        if !player.last_audio.1 || player.next_track.is_none_or(|due| Instant::now() >= due) {
            child.view.read_track(&child.events, ctx);
            player.next_track = Some(Instant::now() + Duration::from_secs(3));
        }
        if let Some(due) = player.next_track {
            ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
        }
    }
    player.last_audio = now;
    match action {
        Handoff::Keep => (),
        Handoff::Web => pause_native(app),
        Handoff::Native => {
            // Only pause standard media on the player origin. Web Audio can
            // also be detached, so silence this child until it stops or the
            // listener explicitly hands audio back.
            child.mute(true);
            child.view.pause_media();
        }
    }
}

// On restore the previous layout is larger than the new client area. Fit
// that virtual page inside the child while its size settles. Never place the
// browser or its transport outside the window, even for the first frame.
fn web_layout(available: Rect, motion: egui::Vec2) -> (Rect, f32) {
    let panel = super::window_motion::page(available, motion.max(egui::Vec2::ZERO));
    let virtual_page = super::window_motion::page(available, motion);
    let fit = (panel.size() / virtual_page.size().max(egui::Vec2::splat(1.))).min_elem();
    (panel, fit.min(1.))
}

fn bounds(panel: Rect, scale: f32) -> wry::Rect {
    let to_px = |n: f32| (n * scale).round() as i32;
    let (x, y) = (to_px(panel.left()), to_px(panel.top()));
    wry::Rect {
        position: wry::dpi::PhysicalPosition::new(x, y).into(),
        size: wry::dpi::PhysicalSize::new(
            (to_px(panel.right()) - x).max(1) as u32,
            (to_px(panel.bottom()) - y).max(1) as u32,
        )
        .into(),
    }
}

pub(super) fn show_dock(app: &mut App, ui: &mut Ui) {
    let Some(dock) = app.spotify_web.dock.take() else {
        return;
    };
    let r = dock.translate(vec2(0., ui.ctx().content_rect().top()));
    let green = egui::Color32::from_rgb(30, 215, 96);
    let bg = egui::Color32::from_rgb(14, 43, 28);
    let mut layer = ui.new_child(egui::UiBuilder::new().id_salt("spotify-dock").max_rect(r));
    layer.set_clip_rect(r);
    let ui = &layer;
    ui.painter().rect_filled(r, 18, bg);
    ui.painter().rect_stroke(
        r,
        18,
        (1., egui::Color32::from_rgb(33, 105, 61)),
        egui::StrokeKind::Inside,
    );
    let y = r.center().y;
    super::service_bar::spotify_mark(ui, pos2(r.left() + 17., y), green, bg);
    let toggle = r.width() >= 74.;
    let left = if toggle {
        r.with_max_x(r.right() - 36.)
    } else {
        r
    };
    if r.width() > 100. {
        app.spotify_web.with_track(|title, artist| {
            let width = r.width() - 78.;
            let line = |s: &str, dy, font, color| {
                let g = widgets::galley(ui, s, font, color, width);
                ui.painter()
                    .galley(pos2(r.left() + 34., y + dy - g.size().y * 0.5), g, color);
            };
            line(
                title,
                if artist.is_empty() { 0. } else { -6. },
                theme::semibold(12.),
                egui::Color32::WHITE,
            );
            if !artist.is_empty() {
                line(
                    artist,
                    7.,
                    theme::regular(10.),
                    egui::Color32::from_rgb(172, 215, 186),
                );
            }
        });
    }
    let action = |area: Rect, name, label: &str| {
        super::dev::tour_target(ui, name, area);
        widgets::named(
            ui.interact(area, ui.scope_id().with(name), egui::Sense::click()),
            label,
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
    };
    if action(left, "spotify-back", crate::tr!("sp-web-back")).clicked() {
        app.spotify_web.return_to_player();
        app.transition_to(ui, Service::Spotify, left.center());
        ui.ctx().request_discard("open Spotify player");
    }
    if toggle {
        let playing = app.spotify_web.playing();
        let center = pos2(r.right() - 19., y);
        let label = if playing {
            crate::tr!("ui-pause")
        } else {
            crate::tr!("ui-play")
        };
        let response = action(r.with_min_x(left.right()), "spotify-play", label);
        ui.painter()
            .circle_filled(center, if response.hovered() { 14. } else { 13. }, green);
        if playing {
            widgets::pause_bars(ui, center, 5., bg);
        } else {
            widgets::play_triangle(ui, center, 5., bg);
        }
        if response.clicked() {
            app.spotify_web
                .control(ui.ctx(), &souvlaki::MediaControlEvent::Toggle);
        }
    }
}

fn header(app: &mut App, ui: &mut Ui) {
    let row = ui.max_rect();
    let right = row.right() - titlebar::right_gap(ui.ctx(), row, 12.);
    let room = right - row.left();
    let muted = app.spotify_web.child.as_ref().is_some_and(|c| c.muted);
    ui.spacing_mut().item_spacing.x = 4.;
    let available =
        room - if app.music_dock.enabled { 54. } else { 0. } - if muted { 38. } else { 0. };
    if available >= 470. {
        let (back, forward) = app
            .spotify_web
            .child
            .as_ref()
            .map_or((false, false), |c| c.events.history.get());
        for (enabled, next, symbol, label) in [
            (back, false, icon::CHEVRON_LEFT, crate::tr!("nav-back")),
            (
                forward,
                true,
                icon::CHEVRON_RIGHT,
                crate::tr!("nav-forward"),
            ),
        ] {
            if ui
                .add_enabled_ui(enabled, |ui| {
                    widgets::icon_button(ui, symbol, 18., label, false)
                })
                .inner
                .clicked()
            {
                app.spotify_web.step(next);
            }
        }
    }
    if available >= 420. && shell::refresh_button(app, ui).clicked() {
        app.refresh();
    }
    if available >= 530.
        && widgets::icon_button(ui, icon::HOUSE, 18., crate::tr!("settings-home"), false).clicked()
    {
        app.spotify_web.navigate(HOME);
    }
    if widgets::icon_button(ui, icon::LIST_MUSIC, 18., crate::tr!("sp-web-tools"), false).clicked()
    {
        app.spotify_web.show_tools();
    }
    if widgets::icon_button(
        ui,
        icon::SETTINGS,
        18.,
        crate::tr!("settings-title"),
        app.settings_open,
    )
    .clicked()
    {
        app.go(Page::Settings);
    }
    if muted
        && widgets::icon_button(ui, icon::VOLUME_X, 18., crate::tr!("sp-web-resume"), true)
            .clicked()
    {
        pause_native(app);
        if let Some(child) = app.spotify_web.child.as_mut() {
            child.mute(false);
        }
    }
    app.service_switch(ui);
    app.music_dock
        .reserve(right, row.center().y, right - ui.cursor().left());
}

/// Mirror the desktop player's rail, search, shelves and transport until
/// its first navigation completes. This is also the backing during a switch.
fn skeleton(ui: &Ui, panel: Rect) {
    let painter = ui.painter().with_clip_rect(panel);
    let bg = egui::Color32::from_gray(18);
    let card = egui::Color32::from_gray(38);
    painter.rect_filled(panel, 0, egui::Color32::BLACK);
    let top = panel.min + vec2(8., 64.);
    let rail = if panel.width() < 980. {
        72.
    } else {
        (panel.width() * 0.22).min(296.)
    };
    let bottom = panel.bottom() - 85.;
    let left = top.x + rail + 8.;
    let right = panel.right() - 8.;
    painter.rect_filled(Rect::from_min_max(top, pos2(left - 8., bottom)), 8, bg);
    painter.rect_filled(
        Rect::from_min_max(pos2(left, top.y), pos2(right, bottom)),
        8,
        bg,
    );
    painter.circle_filled(panel.min + vec2(38., 32.), 16., Service::Spotify.accent());
    let search = Rect::from_center_size(
        panel.center_top() + vec2(0., 32.),
        vec2((panel.width() * 0.45).min(470.), 42.),
    );
    painter.rect_filled(search, 21, card);
    painter.text(
        search.left_center() + vec2(18., 0.),
        egui::Align2::LEFT_CENTER,
        crate::tr!("sp-web-loading"),
        theme::regular(14.),
        egui::Color32::LIGHT_GRAY,
    );
    let rows = painter.with_clip_rect(Rect::from_min_max(top, pos2(right, bottom)));
    for i in 0..8 {
        let at = top + vec2(12., 20. + i as f32 * 62.);
        rows.rect_filled(Rect::from_min_size(at, vec2(46., 46.)), 5, card);
        if rail > 100. {
            rows.rect_filled(
                Rect::from_min_size(at + vec2(58., 14.), vec2(rail - 110., 12.)),
                5,
                card,
            );
        }
    }
    let count = ((right - left - 32.) / 166.).floor().max(3.) as usize;
    let width = (right - left - 32.) / count as f32 - 16.;
    let mut y = top.y + 22.;
    while y < bottom {
        rows.rect_filled(
            Rect::from_min_size(pos2(left + 24., y), vec2(165., 18.)),
            5,
            card,
        );
        for i in 0..count {
            let at = pos2(left + 24. + i as f32 * (width + 16.), y + 38.);
            rows.rect_filled(Rect::from_min_size(at, vec2(width, width)), 6, card);
            rows.rect_filled(
                Rect::from_min_size(at + vec2(0., width + 10.), vec2(width * 0.76, 12.)),
                4,
                card,
            );
        }
        y += width + 94.;
    }
    painter.rect_filled(
        Rect::from_center_size(
            panel.center_bottom() - vec2(0., 28.),
            vec2(panel.width() * 0.4, 4.),
        ),
        2,
        card,
    );
}

pub(super) fn page(app: &mut App, ui: &mut Ui, frame: &eframe::Frame, np: f32, motion: egui::Vec2) {
    app.search_rect = None;
    app.page_insets = [0., 0.];
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ui, |ui| {
            let ctx = ui.ctx().clone();
            let area = ui.max_rect();
            let row = area
                .with_max_y(area.top() + titlebar::HEIGHT)
                .shrink2(vec2(12., 7.));
            let mut top = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(row)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            header(app, &mut top);
            if app.service != Service::Spotify || !app.spotify_web.active() {
                return;
            }
            let available = area.shrink(4.).with_min_y(area.top() + titlebar::HEIGHT);
            // Keep the site's transport inside the client area even on restore.
            let (panel, fit) = web_layout(available, motion);
            let p = &mut app.spotify_web;
            if !panel.is_positive() {
                p.hide();
                return;
            }
            let settings = theme::anim_bool_linear(&ctx, "settings-sheet", app.settings_open, 0.16);
            if np > 0.001
                || app.settings_open
                || settings > 0.001
                || app.dialog.is_some()
                || app.palette.is_open()
                || app.notes_dialog.is_some()
                || app.hotkeys.capturing()
                || egui::Popup::is_any_open(&ctx)
            {
                p.hide();
                return;
            }
            p.panel = Some(panel);
            p.restore_zoom = fit;
            if p.child.is_none() && p.startup.is_none() && !p.failed {
                p.opening = Some(Opening::start(Instant::now()));
                match host::Startup::start(frame, &app.backend.data_dir().join("spotify-web"), &ctx)
                {
                    Ok(startup) => {
                        p.startup = Some(startup);
                    }
                    Err(e) => {
                        log::warn!("Spotify WebView2 startup failed ({:?})", e.code());
                        p.fail();
                    }
                }
            }
            let mut elapsed = p.opening.as_mut().map(|timer| timer.resume(Instant::now()));
            if let Some(result) = p.startup.as_ref().and_then(host::Startup::ready) {
                p.startup = None;
                let url = p.pending.take();
                match result.and_then(|view| {
                    Child::new(
                        view,
                        &ctx,
                        bounds(panel, ctx.pixels_per_point()),
                        url.as_deref().unwrap_or(HOME),
                    )
                }) {
                    Ok(child) => {
                        if super::dev::dev_var("YTM_BACKGROUND").is_some() {
                            log::info!(
                                "Spotify controller ready after {} ms",
                                elapsed.unwrap_or_default().as_millis()
                            );
                        }
                        p.child = Some(child);
                        // Creation may have completed while the listener was
                        // on a different tab. Navigation only starts now.
                        p.opening = Some(Opening::start(Instant::now()));
                        elapsed = Some(Duration::ZERO);
                    }
                    Err(e) => {
                        log::warn!("Spotify WebView2 initialization failed ({:?})", e.code());
                        p.fail();
                    }
                }
            }
            if let (Some(child), Some(elapsed)) = (&p.child, elapsed) {
                if child.events.ready(elapsed) {
                    if super::dev::dev_var("YTM_BACKGROUND").is_some() {
                        log::info!(
                            "Spotify page shown after {} ms, content={}",
                            elapsed.as_millis(),
                            child.events.content_ready.get()
                        );
                    }
                    p.opening = None;
                } else {
                    child.check_content(&ctx);
                    ctx.request_repaint_after(
                        CONTENT_WAIT
                            .saturating_sub(elapsed)
                            .max(Duration::from_millis(500)),
                    );
                }
            }
            if p.opening.is_some()
                && let Some(elapsed) = elapsed
            {
                let timeout = p
                    .child
                    .as_ref()
                    .map_or(LOAD_TIMEOUT, |c| c.events.deadline());
                if elapsed >= timeout {
                    if let Some(c) = &p.child {
                        let e = &c.events;
                        log::debug!("Spotify state on timeout: response={} parsed={} loading={} checking={} navigation={}",
                            e.receiving.get(), e.document_ready.get(), e.loading.get(), e.checking.get(), e.navigation.get());
                    }
                    log::warn!(
                        "Spotify {} timed out after {} active seconds",
                        if p.child.is_some() {
                            "navigation"
                        } else {
                            "controller startup"
                        },
                        timeout.as_secs()
                    );
                    p.fail();
                } else {
                    ctx.request_repaint_after(timeout - elapsed);
                }
            }
            if let Some(c) = &p.child
                && c.events.blocked.replace(false)
            {
                p.notice = Some(Instant::now());
            }
            if let Some(when) = p.notice {
                if let Some(delay) = Duration::from_secs(6).checked_sub(when.elapsed()) {
                    let hint =
                        Rect::from_min_max(panel.min, pos2(panel.right(), panel.top() + 38.));
                    ui.painter().rect_filled(hint, 6., theme::panel(1.));
                    ui.painter().text(
                        hint.center(),
                        egui::Align2::CENTER_CENTER,
                        crate::tr!("sp-web-blocked"),
                        theme::regular(13.),
                        theme::text(),
                    );
                    p.panel = Some(panel.with_min_y(hint.bottom()));
                    ctx.request_repaint_after(delay);
                } else {
                    p.notice = None;
                }
            }
            // Leave room for an origin warning even during first load.
            let panel = p.panel.unwrap_or(panel);
            if !p.failed
                && (p.opening.is_some()
                    || shell::grain_running(&ctx)
                    || p.child
                        .as_ref()
                        .is_none_or(|c| c.presentation != Presentation::Shown))
            {
                skeleton(ui, panel);
                if p.opening.is_some() && elapsed.is_some_and(|t| t >= CONTENT_WAIT) {
                    let text = crate::tr!("sp-web-waiting");
                    ui.painter().with_clip_rect(panel).text(
                        panel.center_bottom() - vec2(0., 58.),
                        egui::Align2::CENTER_CENTER,
                        text,
                        theme::regular(13.),
                        egui::Color32::LIGHT_GRAY,
                    );
                }
            }
            if p.failed {
                let mut stage = ui.new_child(egui::UiBuilder::new().max_rect(panel));
                stage.vertical_centered(|ui| {
                    ui.add_space((panel.height() * 0.5 - 55.).max(0.));
                    ui.label(egui::RichText::new(crate::tr!("sp-web")).font(theme::semibold(20.)));
                    ui.add_space(6.);
                    ui.label(crate::tr!("sp-web-failed"));
                    ui.add_space(12.);
                    if widgets::pill(ui, crate::tr!("sp-web-retry"), None, true).clicked() {
                        p.refresh();
                        ctx.request_repaint();
                    }
                    if ui.link(crate::tr!("sp-web-browser")).clicked() {
                        spotify::open_link(ui, HOME);
                    }
                });
            }
        });
}

// Commit the child's region after the floating player has finished layout.
pub(super) fn present(app: &mut App, ctx: &egui::Context) {
    let pip = if !app.spotify_web.owns_audio() && app.yt_active() && app.yt_preferences.floating {
        ctx.memory(|m| m.area_rect(egui::Id::unique("yt-floating-player")))
    } else {
        None
    };
    let p = &mut app.spotify_web;
    let Some(panel) = p.panel.take() else {
        return;
    };
    if app.service != Service::Spotify || !p.active() || app.settings_open || app.np_open {
        p.hide();
        return;
    }
    if p.opening.is_some()
        || shell::grain_running(ctx)
        || (app.music_dock.enabled && app.music_dock.amount < 1.)
    {
        if let Some(child) = p.child.as_mut() {
            child.set_presentation(Presentation::Preparing);
        }
        return;
    }
    let scale = ctx.pixels_per_point();
    let hole = pip.map(|r| {
        let r = r.expand(2.).translate(-panel.min.to_vec2());
        [r.left(), r.top(), r.right(), r.bottom()].map(|x| (x * scale).round() as i32)
    });
    // Keep Spotify's desktop layout usable at the app's smaller window sizes.
    let zoom = (panel.width() / 880.)
        .min(panel.height() / 550.)
        .min(p.restore_zoom)
        .clamp(0.67, 1.) as f64;
    if let Some(child) = &mut p.child
        && child.layout(bounds(panel, scale), zoom, hole).is_err()
    {
        p.fail();
        ctx.request_repaint();
        return;
    }
    if let Some(child) = &p.child
        && child.presentation == Presentation::Shown
        && let Some(start) = p.returning.take()
    {
        log::debug!(
            "Spotify warm return after {} ms",
            start.elapsed().as_millis()
        );
    }
    if super::dev::isolated_fixture("YTM_TEST_SPOTIFY_WEB")
        && let Some(child) = &p.child
    {
        if p.capture.is_none_or(|(r, _)| r != child.bounds) {
            let size = child.bounds.size.to_physical::<u32>(1.);
            let at = child.bounds.position.to_physical::<i32>(1.);
            log::info!(
                "Spotify viewport x={} y={} width={} height={} zoom={zoom:.2}",
                at.x,
                at.y,
                size.width,
                size.height
            );
            p.capture = Some((child.bounds, Instant::now()));
            ctx.request_repaint_after(Duration::from_secs(3));
        } else if let Some((_, start)) = p.capture
            && start.elapsed() >= Duration::from_secs(3)
        {
            let size = child.bounds.size.to_physical::<u32>(1.);
            let path = app
                .backend
                .data_dir()
                .join(format!("web-{}x{}.png", size.width, size.height));
            if !path.exists() {
                let _ = child.view.capture(&path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_keeps_the_transport_on_screen_while_the_viewport_settles() {
        let a = Rect::from_min_size(pos2(4., 56.), vec2(1192., 720.));
        let (start, z0) = web_layout(a, vec2(-108., -70.));
        let (middle, z1) = web_layout(a, vec2(-30., -18.));
        assert_eq!((start, middle), (a, a));
        assert!(z0 > 0.67 && z0 < z1 && z1 < 1.);
        assert_eq!(web_layout(a, egui::Vec2::ZERO), (a, 1.));
        let (growing, fit) = web_layout(a, vec2(64., 48.));
        assert_eq!(fit, 1.);
        assert!(a.contains_rect(growing) && growing.width() < a.width());
    }

    #[test]
    fn streaming_html_can_be_checked_early_but_cannot_reveal_a_blank_child() {
        let events = Events::default();
        events.loading.set(true);
        assert!(!events.can_probe());
        assert_eq!(events.deadline(), LOAD_TIMEOUT);
        events.receiving.set(true);
        assert!(events.can_probe());
        assert!(!events.ready(LOAD_TIMEOUT));
        assert!(events.deadline() > LOAD_TIMEOUT);
        events.content_ready.set(true);
        assert!(events.ready(Duration::from_secs(1)));
    }

    #[test]
    fn leaving_during_opening_does_not_spend_the_content_or_failure_timeout() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut opening = Opening::start(start);
        let events = Events::default();
        events.document_ready.set(true);
        events.controls_ready.set(true);
        opening.pause(at(2));
        opening.pause(at(5));
        assert_eq!(opening.resume(at(70)), Duration::from_secs(2));
        assert!(!events.ready(opening.resume(at(71))));
        opening.pause(at(72));
        assert_eq!(opening.resume(at(100)), Duration::from_secs(4));
        assert!(!events.ready(opening.resume(at(107))));
        assert!(events.ready(opening.resume(at(108))));
        assert_eq!(opening.resume(at(126)), LOAD_TIMEOUT);
    }

    #[test]
    fn wait_for_main_content_without_waiting_for_every_asset() {
        let events = Events::default();
        events.loading.set(true);
        assert!(!events.ready(Duration::from_secs(14)));
        events.document_ready.set(true);
        assert!(!events.ready(Duration::from_secs(2)));
        events.content_ready.set(true);
        assert!(events.ready(Duration::from_secs(3)));
        assert!(events.loading.get());
        events.content_ready.set(false);
        assert!(!events.ready(Duration::from_secs(12)));
        events.controls_ready.set(true);
        assert!(events.ready(Duration::from_secs(12)));
        events.document_ready.set(false);
        events.loading.set(false);
        assert!(events.ready(Duration::from_secs(13)));
    }

    #[test]
    fn player_and_account_stay_on_spotify() {
        for url in [
            HOME,
            LIBRARY,
            "https://open.spotify.com/search/blue%20sky",
            "https://accounts.spotify.com/login",
            "https://www.spotify.com/account/",
        ] {
            assert!(allowed(url), "{url}");
        }
        for url in [
            "spotify:track:test",
            "http://open.spotify.com/",
            "about:blank",
            "https://open.spotify.com.bad.example/",
            "https://open.spotify.com@bad.example",
            "https://bad.example@accounts.spotify.com",
            "https://open.spotify.com:9999/",
        ] {
            assert!(!allowed(url), "{url}");
        }
    }

    #[test]
    fn switching_tabs_does_not_start_another_player_or_reset_the_destination() {
        let mut player = Player::default();
        assert!(player.active());
        assert!(player.child.is_none());
        player.show_tools();
        player.navigate("file:///wrong");
        assert!(!player.active());
        player.navigate(LIBRARY);
        assert!(player.active());
        player.leave();
        assert!(player.panel.is_none());
        assert_eq!(player.pending.as_deref(), Some(LIBRARY));
        assert!(player.child.is_none());
    }

    #[test]
    fn retry_follows_explicit_user_input() {
        let mut p = Player::default();
        p.fail();
        p.hide();
        assert!(p.failed);
        p.refresh();
        assert!(!p.failed);
        assert!(!p.loading());
    }

    #[test]
    fn newest_audio_wins_once_and_no_handoff_on_silent_navigation() {
        use Handoff::*;
        assert_eq!(handoff((true, false), (true, false)), Keep);
        assert_eq!(handoff((false, true), (false, true)), Keep);
        assert_eq!(handoff((true, false), (true, true)), Web);
        assert_eq!(handoff((false, true), (true, true)), Native);
        assert_eq!(handoff((true, true), (true, true)), Keep);
        assert_eq!(handoff((true, true), (true, false)), Keep);
    }

    #[test]
    fn a_paused_queue_cannot_steal_the_dock() {
        let mut previous = (true, false);
        let mut owner = false;
        for (native, web, expected) in [
            (true, true, true),
            (true, true, true),
            (false, true, true),
            (false, false, true),
            (false, true, true),
            (true, true, false),
            (true, false, false),
            (false, false, false),
            (false, true, true),
            (false, false, true),
            (true, false, false),
        ] {
            let now = (native, web);
            owner = web_owner(owner, previous, now);
            assert_eq!(owner, expected);
            previous = now;
        }
    }

    #[test]
    fn fractional_display_scales_keep_the_child_under_the_header() {
        let panel = Rect::from_min_max(pos2(4., 56.), pos2(1020., 715.));
        for scale in [1., 1.25, 1.5, 2.] {
            let r = bounds(panel, scale);
            let pos = r.position.to_physical::<i32>(1.);
            let size = r.size.to_physical::<i32>(1.);
            assert_eq!(pos.y, (56. * scale).round() as i32);
            assert_eq!(pos.x + size.width, (1020. * scale).round() as i32);
            assert_eq!(pos.y + size.height, (715. * scale).round() as i32);
        }
    }
}
