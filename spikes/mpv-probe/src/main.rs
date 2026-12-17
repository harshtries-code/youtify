//! Phase-0 spike: libmpv hardware decode into our egui 0.37 desktop window.
//!
//! Gate: play the argument video (default: test-1080p60.mp4 beside this
//! crate), overlay shows `hwdec-current` != "no", window/video size, and
//! measured UI fps while playing. Exit (Esc, or SPIKE_AUTOEXIT=1 at file
//! end) prints SPIKE_PASS only when hwdec engaged and fps stayed >= 55.
//!
//! Desktop only — a normal Windows egui window, same stack as the main app.

use std::path::PathBuf;
use std::time::Instant;

struct App {
    player: mpv_probe::MpvPlayer,
    frames: u64,
    fps: f32,
    peak_fps: f32,
    fps_window_start: Instant,
    reported: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut player = mpv_probe::MpvPlayer::default();
        player
            .init_with_eframe(cc)
            .expect("mpv init failed");
        let file = std::env::args()
            .nth(1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("test-1080p60.mp4"));
        player
            .playlist_replace_async(&file, None)
            .expect("mpv load failed");
        eprintln!("SPIKE loaded {file:?}");
        Self {
            player,
            frames: 0,
            fps: 0.0,
            peak_fps: 0.0,
            fps_window_start: Instant::now(),
            reported: false,
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.frames += 1;
        let elapsed = self.fps_window_start.elapsed();
        if elapsed >= std::time::Duration::from_secs(1) {
            self.fps = self.frames as f32 / elapsed.as_secs_f32();
            // Peak while actually playing (not the stall at stream end).
            let dur0 = self.player.duration();
            if dur0 > 2.0 && self.player.time_pos() < dur0 - 1.0 && self.fps > self.peak_fps {
                self.peak_fps = self.fps;
            }
            self.frames = 0;
            self.fps_window_start = Instant::now();
        }
        // Keep frames flowing while video plays (mpv render updates also repaint).
        if !self.player.is_paused() {
            ctx.request_repaint_after(std::time::Duration::from_millis(4));
        }

        egui::CentralPanel::default().show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            if let Some(img) = self.player.image(&rect, ui.painter(), frame) {
                img.paint_at(ui, rect);
            }
            let pos = self.player.time_pos();
            let dur = self.player.duration();
            let hwdec = self.player.hwdec_current();
            let text = format!(
                "pos {pos:.2} / {dur:.2}s  paused={}\n{}x{}\nhwdec-current: {}\nui fps: {:.1}",
                self.player.is_paused(),
                self.player.width() as i32,
                self.player.height() as i32,
                if hwdec.is_empty() { "(pending)" } else { &hwdec },
                self.fps
            );
            egui::Area::new(ui.scope_id().with("spike-stats"))
                .fixed_pos(rect.min + egui::vec2(12.0, 12.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::new()
                        .fill(egui::Color32::from_black_alpha(170))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(text).color(egui::Color32::WHITE).monospace());
                        });
                });

            if !self.reported && dur > 0.0 && pos + 0.15 >= dur {
                self.reported = true;
                let pass = !hwdec.is_empty() && hwdec != "no" && self.peak_fps >= 55.0;
                eprintln!(
                    "SPIKE_RESULT hwdec={hwdec} peak_fps={:.1} last_fps={:.1} pos={pos:.2} dur={dur:.2} {}",
                    self.peak_fps,
                    self.fps,
                    if pass { "SPIKE_PASS" } else { "SPIKE_FAIL" }
                );
                if std::env::var_os("SPIKE_AUTOEXIT").is_some() {
                    // Give the overlay one last frame, then close.
                    ctx.request_repaint_after(std::time::Duration::from_millis(500));
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(600));
                        std::process::exit(0);
                    });
                }
            }
        });
    }
}

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    eframe::run_native(
        "mpv-probe (desktop)",
        eframe::NativeOptions {
            renderer: eframe::Renderer::Glow,
            viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 760.0]),
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
