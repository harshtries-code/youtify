use std::borrow::Cow;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};
use wry::{
    MemoryUsageLevel, NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};

mod origins;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Player,
    Benchmark,
    MediaCheck,
}

struct Probe {
    view: Option<WebView>,
    window: Option<Window>,
    mode: Mode,
    start: Instant,
    step: usize,
    proxy: EventLoopProxy<String>,
    result: Result<(), String>,
}

const STAGES: [(u64, &str); 3] = [(26, "hidden"), (50, "restored"), (68, "closed")];

fn mark(start: Instant, event: &str) {
    println!("{} {event}", start.elapsed().as_millis());
}

impl Probe {
    fn open(&mut self, el: &ActiveEventLoop) -> Result<(), Box<dyn std::error::Error>> {
        let visible = self.mode != Mode::MediaCheck;
        let window = el.create_window(
            Window::default_attributes()
                .with_visible(visible)
                .with_title("Youtify · Spotify web test")
                .with_inner_size(PhysicalSize::new(1366, 768)),
        )?;
        let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("No local app data")?)
            .join("YoutifyWebProbe");
        let profile = match self.mode {
            Mode::Player => "Player",
            Mode::Benchmark => "Benchmark",
            Mode::MediaCheck => "Capabilities",
        };
        let mut context = WebContext::new(Some(base.join(profile)));
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_background_color((18, 18, 18, 255))
            .with_devtools(false)
            .with_download_started_handler(|_, _| false)
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny);
        let start = self.start;
        let builder = if self.mode == Mode::MediaCheck {
            // This local page never visits Spotify, requests a license, or plays audio.
            let proxy = self.proxy.clone();
            builder
                .with_https_scheme(true)
                .with_custom_protocol("capability".into(), |_, _| {
                    wry::http::Response::builder()
                        .header("Content-Type", "text/html")
                        .body(Cow::Borrowed(&include_bytes!("check.html")[..]))
                        .unwrap()
                })
                .with_url("capability://localhost/")
                .with_document_title_changed_handler(move |title| {
                    if title.starts_with("EME ") {
                        let _ = proxy.send_event(title);
                    }
                })
        } else {
            builder
                .with_navigation_handler(origins::allowed)
                .with_url(origins::PLAYER)
                .with_on_page_load_handler(move |event, _| {
                    if matches!(event, PageLoadEvent::Finished) {
                        mark(start, "navigation-finished");
                    }
                })
        };
        self.view = Some(builder.build(&window)?);
        self.window = Some(window);
        mark(self.start, "created");
        Ok(())
    }

    fn visibility(&self, visible: bool) -> wry::Result<()> {
        if let Some(view) = &self.view {
            view.set_visible(visible)?;
            view.set_memory_usage_level(if visible {
                MemoryUsageLevel::Normal
            } else {
                MemoryUsageLevel::Low
            })?;
        }
        Ok(())
    }
}

impl ApplicationHandler<String> for Probe {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_none()
            && let Err(err) = self.open(el)
        {
            self.result = Err(err.to_string());
            el.exit();
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, msg: String) {
        mark(self.start, &msg);
        el.exit();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(size) if self.mode == Mode::Player => {
                if let Err(err) = self.visibility(size.width > 0 && size.height > 0) {
                    eprintln!("Visibility update failed: {err}");
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if el.exiting() {
            return;
        }
        let (seconds, stage) = match self.mode {
            Mode::Player => return,
            Mode::MediaCheck => (20, "timeout"),
            Mode::Benchmark => STAGES[self.step],
        };
        let until = self.start + Duration::from_secs(seconds);
        if Instant::now() < until {
            el.set_control_flow(ControlFlow::WaitUntil(until));
            return;
        }
        mark(self.start, stage);
        if stage == "timeout" || stage == "closed" {
            if stage == "timeout" {
                self.result = Err("Media capability check timed out".into());
            }
            el.exit();
            return;
        }
        let visible = stage == "restored";
        if let Err(err) = self.visibility(visible) {
            self.result = Err(err.to_string());
            el.exit();
            return;
        }
        if let Some(window) = &self.window {
            window.set_visible(visible);
        }
        self.step += 1;
        el.set_control_flow(ControlFlow::WaitUntil(
            self.start + Duration::from_secs(STAGES[self.step].0),
        ));
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = match std::env::args().nth(1).as_deref() {
        None => Mode::Player,
        Some("--benchmark") => Mode::Benchmark,
        Some("--media-check") => Mode::MediaCheck,
        _ => return Err("Expected --benchmark, --media-check or no argument".into()),
    };
    let el = EventLoop::<String>::with_user_event().build()?;
    let mut probe = Probe {
        view: None,
        window: None,
        mode,
        start: Instant::now(),
        step: 0,
        proxy: el.create_proxy(),
        result: Ok(()),
    };
    el.run_app(&mut probe)?;
    probe.result.map_err(Into::into)
}
