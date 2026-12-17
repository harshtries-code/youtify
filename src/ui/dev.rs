//! Dev hooks: test screenshots, the theme tour, frame pacing and `YTM_*` variables.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::App;

impl App {
    // Select a real, read-only route for isolated visual tours. Never run
    // these inputs on the normal profile or synthesize a signed-in state.
    pub(super) fn tour_route(&mut self) {
        use crate::service::Service;
        use super::{Page, pages::SettingsTab, yt_nav::Route};
        if dev_var("YTM_BACKGROUND").is_none() || dev_var("YTM_SCRIPT_DIR").is_none()
            || dev_var("YTM_MUTE").is_none() || dev_var("YTM_SAVE_SESSION").is_some() {
            return;
        }
        #[cfg(windows)]
        if self.service == Service::Spotify && (isolated_fixture("YTM_TEST_FEED")
            || matches!(dev_var("YTM_TOUR_ROUTE"), Some("library" | "playlist" | "filter"))) {
            self.spotify_web.show_tools();
        }
        if isolated_fixture("YTM_TEST_FEED") {
            let state = dev_var("YTM_FEED_STATE").expect("fixture needs a feed state");
            log::info!("tour fixture {state}");
            let labels = [
                "Echo",
                "A much longer title that needs to wrap without pushing the next card away",
                "夕暮れの散歩 · Improvisations for two pianos and strings",
                "AnUnbrokenWordThatShouldNeverOverflowTheFollowingColumnOrTheWindow",
            ];
            match self.service {
                Service::YouTube => {
                    self.yt_requests.cancel_slot(crate::yt::Slot::Feed);
                    self.yt_home = None;
                    match state {
                        "loading" => {
                            self.yt_requests.start(crate::yt::Slot::Feed, self.service_gen, self.backend.api().epoch());
                        }
                        "error" => self.yt_failed = Some(crate::tr!("yt-offline").to_owned()),
                        "empty" => self.yt_home = Some(Default::default()),
                        "labels" => self.yt_home = Some(crate::yt::HomeFeed {
                            items: labels.iter().enumerate().map(|(i, label)| crate::yt::VideoItem {
                                id: format!("fixture-{i}"),
                                title: (*label).into(),
                                channel: Some(labels[3 - i].into()),
                                duration: Some("1:23:45".into()),
                                ..Default::default()
                            }).collect(),
                            ..Default::default()
                        }),
                        // Long feed for the scroll benchmark: real cards, mixed titles,
                        // ordinary rows and repeated Shorts shelves, local pictures. No
                        // preview fetch either: a card's video would be a live request.
                        "perf-120" | "perf-1200" => {
                            let cards = if state == "perf-120" { 120 } else { 1200 };
                            self.yt_preferences.previews = false;
                            self.yt_home = Some(perf_feed(cards));
                        }
                        _ => panic!("unknown YouTube fixture"),
                    }
                }
                Service::Spotify => self.spotify.tour_feed(state, &labels, self.transfer.library_epoch()),
                Service::YouTubeMusic => panic!("unsupported service fixture"),
            }
            return;
        }
        match (self.service, dev_var("YTM_TOUR_ROUTE")) {
            (_, Some("gallery")) => {
                self.go(Page::Settings);
                self.settings_tab = SettingsTab::Themes;
                self.settings_page = true;
            }
            (Service::YouTube, Some("search")) => {
                self.search_text = "lofi".into();
                self.yt_visit(Route::Search("lofi".into()));
                self.search_refocus = true;
            }
            (Service::YouTube, Some("watch-gear" | "comments")) => {
                self.yt_visit(Route::Watch("dQw4w9WgXcQ".into()));
            }
            (Service::YouTube, Some("shorts")) => self.yt_visit(Route::Shorts),
            (Service::Spotify, Some("library")) => self.spotify.go(true),
            (Service::Spotify, Some("playlist")) => {
                let mut browser = std::mem::take(&mut self.spotify);
                browser.tour_playlist(self);
                self.spotify = browser;
            }
            _ => {}
        }
    }

    /// Dev hook: `YTM_SKIP=<secs>` skips to the next song once a song has played that
    /// long, and logs how many it has skipped: memory over many song changes (#107).
    pub(super) fn dev_skip(&mut self, ctx: &egui::Context, now: f64) {
        use std::sync::Mutex;
        let Some(every) = dev_var("YTM_SKIP").and_then(|v| v.parse::<f64>().ok()) else { return };
        // When the current song started playing, and how many songs have been skipped.
        static STATE: Mutex<(Option<f64>, usize)> = Mutex::new((None, 0));
        ctx.request_repaint_after(Duration::from_millis(500));
        let mut state = STATE.lock().unwrap();
        if !self.playing() || self.buffering {
            return;
        }
        let since = *state.0.get_or_insert(now);
        if now - since >= every {
            state.0 = None;
            state.1 += 1;
            log::info!("skip: {} songs", state.1);
            self.next();
        }
    }

    /// Dev hook: `YTM_THEME_TOUR=<secs>` steps through every theme preset from
    /// `YTM_SCREENSHOT_AT`, saving `<YTM_SCREENSHOT stem>_<id>.png` for each, then exits.
    pub(super) fn theme_tour(&mut self, ctx: &egui::Context, now: f64) {
        let Some(path) = dev_var("YTM_SCREENSHOT").map(std::path::PathBuf::from) else { return };
        let at: f64 = dev_var("YTM_SCREENSHOT_AT").and_then(|v| v.parse().ok()).unwrap_or(8.0);
        let step: f64 = dev_var("YTM_THEME_TOUR").and_then(|v| v.parse().ok()).unwrap_or(3.0);
        // YTM_TOUR_ONLY=id,id limits the tour to those presets.
        let only = dev_var("YTM_TOUR_ONLY").unwrap_or_default();
        let all: Vec<&crate::preset::Preset> = crate::preset::catalog(self.service).filter(|p| only.is_empty() || only.split(',').any(|o| o == p.id)).collect();
        ctx.request_repaint_after(Duration::from_millis(100));
        if now < at {
            return;
        }
        // Use a capture barrier, not a wall-clock slot. Compiling a new
        // shader or saving a large PNG can take longer than an entire step.
        static SAVED: AtomicUsize = AtomicUsize::new(0);
        let n = SAVED.load(Ordering::Acquire);
        let Some(preset) = all.get(n) else {
            self.quit(ctx);
            return;
        };
        let timer = egui::Id::unique("tour-start");
        if self.theme_id != preset.id || (preset.design.is_some() && self.accent_source != super::AccentSource::Theme) {
            self.select_preset(&preset.id);
            ctx.data_mut(|d| d.remove::<f64>(timer));
            ctx.request_repaint();
            return;
        }
        if crate::preset::active().id != preset.id {
            ctx.request_repaint();
            return;
        }
        let start = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(timer, || now));
        let shot_id = egui::Id::unique("tour-shot");
        let requested: usize = ctx.data(|d| d.get_temp(shot_id)).unwrap_or(usize::MAX);
        if requested != n && now - start >= step.max(0.05) {
            ctx.data_mut(|d| d.insert_temp(shot_id, n));
            let id = preset.id.clone();
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let out = path.with_file_name(format!("{stem}_{n:02}_{id}.png"));
            ctx.request_screenshot(move |img| {
                let [w, h] = img.size;
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                match image::RgbaImage::from_raw(w as u32, h as u32, bytes).map(|im| im.save(&out)) {
                    Some(Ok(())) => log::info!("tour screenshot saved: {id}"),
                    other => log::warn!("tour screenshot failed: {other:?}"),
                }
                SAVED.store(n + 1, Ordering::Release);
            });
        }
    }
}

/// Dev hook: `YTM_SCREENSHOT=out.png` saves the app's own framebuffer after
/// `YTM_SCREENSHOT_AT` seconds (default 8), independent of OS window capture.
/// `YTM_SCREENSHOT_BURST=<n>` instead keeps the next n frames from `YTM_SCREENSHOT_AT`
/// (in memory, so saving doesn't slow them) and then writes `<stem>_<i>_<ms>.png`,
/// `ms` being each frame's time: a filmstrip of an animation and its frame pacing.
pub(super) fn dev_screenshot(ctx: &egui::Context, now: f64) {
    let Some(path) = dev_var("YTM_SCREENSHOT") else { return };
    let at: f64 = dev_var("YTM_SCREENSHOT_AT").and_then(|v| v.parse().ok()).unwrap_or(8.0);
    if let Some(n) = dev_var("YTM_SCREENSHOT_BURST").and_then(|v| v.parse::<usize>().ok()) {
        static FRAMES: std::sync::Mutex<Vec<(f64, Arc<egui::ColorImage>)>> = std::sync::Mutex::new(Vec::new());
        static REQUESTED: AtomicUsize = AtomicUsize::new(0);
        static DONE: AtomicBool = AtomicBool::new(false);
        if DONE.load(Ordering::Relaxed) {
            return;
        }
        if now >= at && REQUESTED.load(Ordering::Relaxed) < n {
            REQUESTED.fetch_add(1, Ordering::Relaxed);
            let c = ctx.clone();
            ctx.request_screenshot(move |img| {
                FRAMES.lock().unwrap().push((now, img));
                c.request_repaint();
            });
            ctx.request_repaint();
        } else if now < at {
            ctx.request_repaint_after(Duration::from_secs_f64(at - now));
        } else if FRAMES.lock().unwrap().len() == n {
            let path = std::path::PathBuf::from(path);
            let shots = std::mem::take(&mut *FRAMES.lock().unwrap());
            DONE.store(true, Ordering::Relaxed);
            std::thread::spawn(move || {
                let t0 = shots[0].0;
                for (i, (t, img)) in shots.iter().enumerate() {
                    let [w, h] = img.size;
                    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                    let out = path.with_file_name(format!("{}_{i:03}_{:04}.png", path.file_stem().unwrap_or_default().to_string_lossy(), ((t - t0) * 1000.0) as u32));
                    if let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                        let _ = img.save(out);
                    }
                }
                log::info!("screenshot saved ({} frames)", shots.len());
            });
        }
        return;
    }
    let requested = egui::Id::unique("dev-shot-requested");
    if now >= at && !ctx.data(|d| d.get_temp::<bool>(requested).unwrap_or(false)) {
        ctx.data_mut(|d| d.insert_temp(requested, true));
        ctx.request_screenshot(move |img| {
            let [w, h] = img.size;
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            match image::RgbaImage::from_raw(w as u32, h as u32, bytes).map(|i| i.save(&path)) {
                Some(Ok(())) => log::info!("screenshot saved"),
                other => log::warn!("screenshot failed: {other:?}"),
            }
        });
    } else if now < at {
        ctx.request_repaint_after(Duration::from_secs_f64(at - now));
    }
}

/// Dev hook: `YTM_SCRIPT="<secs>:<step>;…"` drives a test window that has no mouse or
/// keyboard, with seconds from the first frame. Steps: `m:x,y` moves the pointer, `c:x,y`
/// clicks, `d:x,y` and `u:x,y` press and let go there (a drag, with moves between), `md:x,y` and `mu:x,y` the same with the middle button, `r:w,h` resizes, `t:text` types, `k:esc` presses Esc (`k:f` F, `k:enter` Enter, `k:ArrowLeft` ←, and so on), `w:n` scrolls n lines (down), `f:n` flicks a touchpad n pixels (down) over 0.1 s, `s:name` saves `<YTM_SCRIPT_DIR>/name.png`, `q` quits.
pub(super) fn dev_script(app: &mut App, ctx: &egui::Context, raw: &mut egui::RawInput) {
    use std::sync::OnceLock;
    use std::time::Instant;
    enum Step {
        Move(egui::Pos2),
        Target(&'static str, Option<bool>),
        Press(egui::Pos2, egui::PointerButton, bool),
        Resize(egui::Pos2),
        Text(&'static str),
        Key(egui::Key),
        Wheel(f32),
        Swipe(egui::TouchPhase, f32),
        Shot(&'static str),
        /// `p:<name>`: `perf-mark <name> <epoch_ms>`, a stage boundary for the perf harness.
        Mark(&'static str),
        Quit,
    }
    let Some(script) = dev_var("YTM_SCRIPT") else { return };
    // A background script has no OS keyboard focus. Focused input tests opt
    // into the viewport flag that drives text editing and caret rendering.
    if dev_var("YTM_SCRIPT_FOCUS").is_some() && dev_var("YTM_BACKGROUND").is_some() {
        raw.focused = true;
    }
    static START: OnceLock<Instant> = OnceLock::new();
    static STEPS: OnceLock<Vec<(f64, Step)>> = OnceLock::new();
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let steps = STEPS.get_or_init(|| {
        let point = |v: &str| v.split_once(',').and_then(|(x, y)| Some(egui::pos2(x.parse().ok()?, y.parse().ok()?)));
        let button = |kind: &str| if kind.starts_with('m') { egui::PointerButton::Middle } else { egui::PointerButton::Primary };
        let mut steps = Vec::new();
        for step in script.split(';') {
            let mut parts = step.splitn(3, ':');
            let (Some(at), Some(kind)) = (parts.next().and_then(|t| t.trim().parse::<f64>().ok()), parts.next()) else { continue };
            let value = parts.next().unwrap_or("");
            match (kind, point(value)) {
                ("m", Some(p)) => steps.push((at, Step::Move(p))),
                ("a", _) => steps.extend([
                    (at, Step::Target(value, None)),
                    (at + 0.2, Step::Target(value, Some(true))),
                    (at + 0.3, Step::Target(value, Some(false))),
                ]),
                ("c", Some(p)) => steps.extend([(at, Step::Move(p)), (at + 0.2, Step::Press(p, egui::PointerButton::Primary, true)), (at + 0.3, Step::Press(p, egui::PointerButton::Primary, false))]),
                // Press and let go as two steps, with moves between them: a drag.
                ("d" | "md", Some(p)) => steps.extend([(at, Step::Move(p)), (at, Step::Press(p, button(kind), true))]),
                ("u" | "mu", Some(p)) => steps.extend([(at, Step::Move(p)), (at, Step::Press(p, button(kind), false))]),
                ("r", Some(p)) => steps.push((at, Step::Resize(p))),
                ("t", _) => steps.push((at, Step::Text(value))),
                ("k", _) if let Some(key) = script_key(value) => steps.push((at, Step::Key(key))),
                ("w", _) if value.parse::<f32>().is_ok() => steps.push((at, Step::Wheel(value.parse().unwrap_or(0.0)))),
                ("f", _) if value.parse::<f32>().is_ok() => {
                    let n: f32 = value.parse().unwrap_or(0.0);
                    steps.push((at, Step::Swipe(egui::TouchPhase::Start, n / 6.0)));
                    steps.extend((1..6).map(|i| (at + 0.02 * f64::from(i), Step::Swipe(egui::TouchPhase::Move, n / 6.0))));
                    steps.push((at + 0.11, Step::Swipe(egui::TouchPhase::End, 0.0)));
                }
                ("s", _) => steps.push((at, Step::Shot(value))),
                ("p", _) => steps.push((at, Step::Mark(value))),
                ("q", _) => steps.push((at, Step::Quit)),
                _ => log::warn!("YTM_SCRIPT: can't read {step}"),
            }
        }
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        steps
    });
    let now = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    let mut next = NEXT.load(Ordering::Relaxed);
    while let Some((_, step)) = steps.get(next).filter(|(at, _)| *at <= now) {
        next += 1;
        match step {
            Step::Move(p) => raw.events.push(egui::Event::PointerMoved(*p)),
            Step::Target(name, pressed) => {
                let key = egui::Id::unique(("script-target", name));
                let target = ctx.data(|d| d.get_temp::<(u64, egui::Pos2)>(key));
                let point = key.with("click");
                if pressed.is_none() {
                    let fresh = target.filter(|(frame, _)| ctx.cumulative_pass_nr().saturating_sub(*frame) <= 2);
                    ctx.data_mut(|d| d.insert_temp(point, fresh.map(|(_, pos)| pos)));
                }
                if let Some(pos) = ctx.data(|d| d.get_temp::<Option<egui::Pos2>>(point)).flatten() {
                    if let Some(pressed) = pressed {
                        raw.events.push(egui::Event::PointerButton {
                            pos, button: egui::PointerButton::Primary, pressed: *pressed, modifiers: egui::Modifiers::NONE,
                        });
                    } else {
                        log::info!("tour input {name} at {pos:?}");
                        raw.events.push(egui::Event::PointerMoved(pos));
                    }
                } else if pressed.is_none() {
                    log::warn!("tour target unavailable: {name}");
                }
            }
            Step::Press(p, button, pressed) => raw.events.push(egui::Event::PointerButton { pos: *p, button: *button, pressed: *pressed, modifiers: egui::Modifiers::NONE }),
            Step::Resize(p) => ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(p.to_vec2())),
            Step::Text(text) => raw.events.push(egui::Event::Text((*text).to_owned())),
            // Positive scrolls down, in lines.
            Step::Wheel(n) => {
                raw.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, -*n), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel });
                input_injected();
            }
            Step::Swipe(phase, n) => {
                raw.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -*n), phase: *phase, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Unknown });
                input_injected();
            }
            Step::Key(key) => {
                for pressed in [true, false] {
                    raw.events.push(egui::Event::Key { key: *key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE });
                }
            }
            Step::Shot(name) => {
                let path = std::path::Path::new(dev_var("YTM_SCRIPT_DIR").unwrap_or(".")).join(shot_file(name));
                ctx.request_screenshot(move |img| {
                    let [w, h] = img.size;
                    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                    if let Some(Err(e)) = image::RgbaImage::from_raw(w as u32, h as u32, bytes).map(|i| i.save(&path)) {
                        log::warn!("screenshot failed: {e}");
                    }
                });
            }
            Step::Mark(name) => {
                log::info!("perf-mark {name} {} {:.3}", super::perf::epoch_ms(), raw.time.unwrap_or(0.0));
                input_layout_flush(name);
            }
            Step::Quit => app.quit(ctx),
        }
    }
    NEXT.store(next, Ordering::Relaxed);
    // A repaint asked for here wouldn't last the frame: an idle window has to be kept going.
    static TICKING: AtomicBool = AtomicBool::new(false);
    if !TICKING.swap(true, Ordering::Relaxed) {
        let ctx = ctx.clone();
        // Until the script ends: a test of what happens after it shouldn't see these frames.
        std::thread::spawn(move || {
            // YTM_IDLE_GAPS=1: when the next step is more than a quarter second away,
            // wake once for it instead of ticking, so an idle stage measures the app
            // rather than this ticker.
            let gaps = dev_var("YTM_IDLE_GAPS").is_some();
            while NEXT.load(Ordering::Relaxed) < STEPS.get().map_or(usize::MAX, Vec::len) {
                if gaps
                    && let Some((at, _)) = STEPS.get().and_then(|s| s.get(NEXT.load(Ordering::Relaxed)))
                {
                    let now = START.get().map_or(0.0, |s| s.elapsed().as_secs_f64());
                    let wait = at - now;
                    if wait > 0.25 {
                        ctx.request_repaint_after(Duration::from_secs_f64(wait));
                        std::thread::sleep(Duration::from_secs_f64(wait));
                        continue;
                    }
                }
                ctx.request_repaint();
                std::thread::sleep(Duration::from_millis(30));
            }
            ctx.request_repaint();
        });
    }
}

/// Injection to the first non-discarded UI pass. This excludes script scheduling
/// jitter. It cannot measure display latency or when a scroll offset becomes visible.
static INJECTED: std::sync::Mutex<Vec<std::time::Instant>> = std::sync::Mutex::new(Vec::new());
static LAYOUT_US: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

fn input_injected() {
    if super::perf::on() {
        INJECTED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(std::time::Instant::now());
    }
}

/// Called once at the end of each `ui` pass: anything injected before this pass
/// has now been laid out, so its wait is done.
pub(super) fn input_layout() {
    let mut injected = INJECTED.lock().unwrap_or_else(|e| e.into_inner());
    if injected.is_empty() {
        return;
    }
    let now = std::time::Instant::now();
    let mut done = LAYOUT_US.lock().unwrap_or_else(|e| e.into_inner());
    for at in injected.drain(..) {
        done.push(now.saturating_duration_since(at).as_micros().min(u128::from(u32::MAX)) as u32);
    }
}

/// Stage boundary: `input-layout stage=<name> n=… p50_us=… p95_us=… p99_us=… max_us=…`.
fn input_layout_flush(stage: &str) {
    let mut samples = {
        let mut done = LAYOUT_US.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *done)
    };
    if samples.is_empty() {
        return;
    }
    samples.sort_unstable();
    let rank = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
    log::info!(
        "input-layout stage={stage} n={} p50_us={} p95_us={} p99_us={} max_us={}",
        samples.len(),
        rank(50),
        rank(95),
        rank(99),
        samples[samples.len() - 1]
    );
}

/// Record the first visible hit area on this pass. Scripted clicks go through
/// normal pointer events and hit testing, never directly invoke an action.
pub(super) fn tour_target(ui: &egui::Ui, name: &str, rect: egui::Rect) {
    if dev_var("YTM_BACKGROUND").is_none() || dev_var("YTM_SCRIPT").is_none()
        || !ui.clip_rect().contains(rect.center()) || !ui.is_visible() {
        return;
    }
    let frame = ui.ctx().cumulative_pass_nr();
    let key = egui::Id::unique(("script-target", name));
    ui.ctx().data_mut(|d| {
        if d.get_temp::<(u64, egui::Pos2)>(key).is_none_or(|(n, _)| n != frame) {
            d.insert_temp(key, (frame, rect.center()));
        }
    });
}

/// `YTM_SCRIPT`'s `s:<name>`, as a file: `.png` added unless it's there already (#362).
fn shot_file(name: &str) -> String {
    if name.ends_with(".png") { name.to_owned() } else { format!("{name}.png") }
}

/// `YTM_SCRIPT`'s `k:<key>`: a key by egui's name for it, the first letter in either case.
/// Uppercasing the whole name found letters but no longer "Enter", "Tab" or the arrows.
fn script_key(name: &str) -> Option<egui::Key> {
    let mut chars = name.chars();
    let first = chars.next()?;
    egui::Key::from_name(name).or_else(|| egui::Key::from_name(&format!("{}{}", first.to_uppercase(), chars.as_str())))
}

/// Faults belong only to a muted, scripted, disposable profile.
pub(crate) fn isolated_fixture(name: &str) -> bool {
    dev_var(name) == Some("1")
        && dev_var("YTM_BACKGROUND") == Some("1")
        && dev_var("YTM_MUTE") == Some("1")
        && dev_var("YTM_SCRIPT").is_some()
        && dev_var("YTM_SAVE_SESSION").is_none()
        && dev_var("YTM_SCRIPT_DIR").is_some_and(|dir| {
            std::path::Path::new(dir).file_name().is_some_and(|f| f.to_string_lossy().starts_with("tour-"))
                && std::env::var_os("YOUTIFY_DATA_DIR").as_deref() == Some(std::ffi::OsStr::new(dir))
        })
}

/// A `YTM_*` dev hook, read once: several are checked every frame.
pub(super) fn dev_var(name: &str) -> Option<&'static str> {
    static VARS: std::sync::OnceLock<std::collections::HashMap<String, String>> = std::sync::OnceLock::new();
    VARS.get_or_init(|| {
        std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))).filter(|(k, _)| k.starts_with("YTM_")).collect()
    })
    .get(name)
    .map(String::as_str)
}

/// Dev hook: `YTM_PROBE=1` logs, each time the pointer stops somewhere new (`YTM_SCRIPT`'s
/// `m:x,y`), whether a press there would go to the title bar (move the window, maximize on
/// a double-click), and how many widgets are under it.
pub(super) fn dev_probe(ctx: &egui::Context) {
    use std::sync::Mutex;
    if dev_var("YTM_PROBE").is_none() {
        return;
    }
    static LAST: Mutex<Option<egui::Pos2>> = Mutex::new(None);
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    {
        let mut last = LAST.lock().unwrap();
        if *last == Some(p) {
            return;
        }
        *last = Some(p);
    }
    let (hovered, under) = ctx.viewport(|v| (v.interact_widgets.hovered.clone(), v.interact_widgets.contains_pointer.len()));
    let names = ["main", "main-over", "band-back", "capsule-back", "now-playing", "queue-float"];
    let title = names.iter().any(|n| hovered.contains(&egui::Id::unique(("titlebar-drag", *n)))) || hovered.contains(&egui::Id::unique("np-full-top"));
    log::info!("probe {:.0},{:.0}: title bar {}, {} hovered, {under} under", p.x, p.y, if title { "yes" } else { "NO" }, hovered.len());
}

/// The long-feed benchmark fixture (`YTM_FEED_STATE=perf-120`, `perf-1200`): real cards,
/// mixed title lengths, ordinary rows and repeated Shorts shelves, local pictures
/// (`perf-thumb://` in [`crate::images`]). Ids are the fixture's own, so nothing in it
/// can be requested from a service.
fn perf_feed(cards: usize) -> crate::yt::HomeFeed {
    use crate::model::Thumb;
    use crate::yt::{HomeFeed, VideoItem};
    const TITLES: [&str; 8] = [
        "A short title",
        "Rain on a tin roof, recorded in one unbroken take",
        "夕暮れの散歩 · Improvisations for two pianos and strings",
        "How one small change made the whole board run twice as fast",
        "AnUnbrokenWordThatShouldNeverOverflowTheFollowingColumnOrTheWindow",
        "Cathedral acoustics explained with a single click and a very long echo",
        "Q&A",
        "Building a synthesizer from nothing but a spreadsheet and patience",
    ];
    const CHANNELS: [&str; 5] = [
        "Northlight Studio",
        "Lumen",
        "夕暮れレコード",
        "A channel with a fairly long name",
        "Field Notes",
    ];
    let mut items = Vec::with_capacity(cards);
    for i in 0..cards {
        // 20 ordinary cards, then one Shorts shelf of 12, repeating.
        let short = i % 32 >= 20;
        let title = TITLES[(i * 5 + i / 7) % TITLES.len()];
        items.push(VideoItem {
            id: format!("perf-{i:04}"),
            title: format!("{title} #{i}"),
            channel: Some(CHANNELS[i % CHANNELS.len()].into()),
            channel_id: Some(format!("UCperf{i:04}")),
            duration: (!short).then(|| format!("{}:{:02}", 1 + i % 9, (i * 7) % 60)),
            views: Some(format!("{} views", 1 + i % 900)),
            published: Some(format!("{} years ago", 1 + i % 5)),
            thumbs: vec![Thumb { url: format!("perf-thumb://{i}"), width: 480, height: 270 }],
            short,
            ..Default::default()
        });
    }
    HomeFeed { items, ..Default::default() }
}

/// YTM_MEM logs texture, image cache and audio buffer use. Use Get-Process for working set.
pub(super) fn dev_memory(app: &App, ctx: &egui::Context, now: f64) {
    use std::sync::Mutex;
    let Some(every) = dev_var("YTM_MEM").and_then(|v| v.parse::<f64>().ok()) else { return };
    static LAST: Mutex<f64> = Mutex::new(f64::NEG_INFINITY);
    {
        let mut last = LAST.lock().unwrap();
        if now - *last < every {
            ctx.request_repaint_after(Duration::from_secs_f64(every - (now - *last)));
            return;
        }
        *last = now;
    }
    #[cfg(feature = "mpv-hw")]
    let hd = app.yt_mpv.as_ref().map(|p| (p.playback_started(), p.hwdec_current(), p.has_texture()));
    #[cfg(not(feature = "mpv-hw"))]
    let hd: Option<(bool, String, bool)> = None;
    log::info!(
        "owners: yt_workers={} sp_reads={} software_player={} mpv(started,hwdec,texture)={hd:?}",
        crate::backend::YT_WORKERS.load(Ordering::Relaxed),
        super::spotify::ACTIVE_READS.load(Ordering::Relaxed),
        app.yt_video.as_ref().is_some_and(|(_, player)| player.is_some())
    );
    let mb = |b: usize| b as f64 / (1024.0 * 1024.0);
    let (count, textures, biggest) = {
        let tm = ctx.tex_manager();
        let tm = tm.read();
        let mut all: Vec<(usize, String)> = tm.allocated().map(|(_, m)| (m.bytes_used(), m.name.clone())).collect();
        all.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        let total = all.iter().map(|a| a.0).sum::<usize>();
        let top: Vec<String> = all.iter().take(3).map(|(b, n)| format!("{} {:.1}", n.chars().take(48).collect::<String>(), mb(*b))).collect();
        (all.len(), total, top.join(", "))
    };
    let atlas = ctx.fonts(|f| f.font_image_size());
    let loaders = ctx.loaders();
    let bytes: usize = loaders.bytes.lock().iter().map(|l| l.byte_size()).sum();
    let images: usize = loaders.image.lock().iter().map(|l| l.byte_size()).sum();
    let tex_loaders: usize = loaders.texture.lock().iter().map(|l| l.byte_size()).sum();
    log::info!(
        "mem: {count} textures {:.1} MB (loader {:.1}); font atlas {}x{}; bytes {:.1} MB, decoded {:.1} MB; {} audio buffers [{biggest}]",
        mb(textures),
        mb(tex_loaders),
        atlas[0],
        atlas[1],
        mb(bytes),
        mb(images),
        crate::stream::LIVE.load(std::sync::atomic::Ordering::Relaxed),
    );
}

#[cfg(test)]
mod script_key_tests {
    use super::script_key;
    use egui::Key;

    #[test]
    fn a_key_is_found_by_its_name_in_either_case() {
        assert_eq!(script_key("f"), Some(Key::F));
        assert_eq!(script_key("esc"), Some(Key::Escape));
        assert_eq!(script_key("enter"), Some(Key::Enter));
        assert_eq!(script_key("Enter"), Some(Key::Enter));
        assert_eq!(script_key("tab"), Some(Key::Tab));
        assert_eq!(script_key("space"), Some(Key::Space));
        assert_eq!(script_key("ArrowLeft"), Some(Key::ArrowLeft));
        assert_eq!(script_key("F11"), Some(Key::F11));
        assert_eq!(script_key("nope"), None);
        assert_eq!(script_key(""), None);
    }
}
