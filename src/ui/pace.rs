//! Frame pacing: no more frames than the screen can show.
//!
//! Vsync holds frames to the refresh rate, unless the graphics driver is set to force it
//! off (NVIDIA's "Vertical sync: Off"): then every input event is a frame, ~1000 fps
//! with a 1000 Hz mouse (issue #71).

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static STATE: Mutex<Option<Pace>> = Mutex::new(None);

struct Pace {
    last: Instant,
    gap: Option<Duration>,
    gap_checked: Instant,
    window: Instant,
    frames: u32,
    worst: Duration,
    samples: Vec<(u64, Duration)>,
}

fn percentile(sorted: &[Duration], percent: usize) -> u128 {
    sorted[(sorted.len() * percent).div_ceil(100) - 1].as_micros()
}

/// Waits out the rest of the gap since the last frame. The gap is a little under one
/// refresh, so a working vsync sets the pace and this never waits. Only where the app
/// can ask the refresh rate (Windows); elsewhere a guess could hold back a faster screen.
///
/// eframe has no hook after a frame is shown, so the wait comes after input is read:
/// input that arrives meanwhile shows a frame later, about what vsync costs anyway.
///
/// Dev hooks: YTM_FPS=<hz> holds each frame to exactly 1/<hz> s instead, as vsync does
/// on a visible window of that refresh rate (test windows sit off-screen, where Windows
/// gives them ~21 fps); YTM_FPS_LOG logs the rate reached every 5 s.
pub(super) fn frame(ctx: &egui::Context) {
    // A second pass in the same frame is no new frame.
    if ctx.current_pass_index() > 0 {
        return;
    }
    static DEV_HZ: OnceLock<Option<f64>> = OnceLock::new();
    let dev_hz = *DEV_HZ.get_or_init(|| std::env::var("YTM_FPS").ok().and_then(|v| v.parse().ok()));
    let gap = || match dev_hz {
        Some(hz) => Some(Duration::from_secs_f64(1.0 / hz)),
        None => crate::fullscreen::refresh_rate().map(|hz| Duration::from_secs_f64(0.9 / hz)),
    };
    let mut st = STATE.lock().unwrap();
    let now = Instant::now();
    static RECORD: OnceLock<bool> = OnceLock::new();
    let record = *RECORD.get_or_init(|| std::env::var_os("YTM_FPS_LOG").is_some());
    let p = st.get_or_insert_with(|| Pace { last: now, gap: gap(), gap_checked: now, window: now, frames: 0, worst: Duration::ZERO, samples: Vec::new() });
    // The window may have moved to a screen with another refresh rate.
    if now - p.gap_checked >= Duration::from_secs(1) {
        p.gap = gap();
        p.gap_checked = now;
    }
    if let Some(next) = p.gap.map(|g| p.last + g)
        && next > now
    {
        let waited = super::perf::mark();
        std::thread::sleep(next - now);
        super::perf::add(super::perf::Bucket::Wait, waited);
    }
    let start = Instant::now();
    p.worst = p.worst.max(start - p.last);
    if record {
        p.samples.push((super::perf::epoch_ms(), start - p.last));
    }
    p.last = start;
    p.frames += 1;
    let span = p.last.duration_since(p.window).as_secs_f64();
    if span >= 5.0 {
        if record {
            let n = p.samples.len();
            // Strictly over the threshold, per thousand intervals.
            let mut sorted: Vec<_> = p.samples.iter().map(|&(_, d)| d).collect();
            sorted.sort_unstable();
            // partition_point counts what is within the threshold, sorted ascending.
            let over33 = n - sorted.partition_point(|d| *d <= Duration::from_micros(33_300));
            let over50 = n - sorted.partition_point(|d| *d <= Duration::from_millis(50));
            let per_k = |count: usize| count as f64 * 1000.0 / n as f64;
            log::info!("fps {:.1}, longest frame {} ms, n={} p50_us={} p95_us={} p99_us={} over33_per_k={} over50_per_k={}",
                p.frames as f64 / span, p.worst.as_millis(), n,
                percentile(&sorted, 50), percentile(&sorted, 95), percentile(&sorted, 99),
                per_k(over33), per_k(over50));
            if let Some(path) = dump_path() {
                dump_samples(path, &p.samples);
            }
            p.samples.clear();
        }
        super::perf::flush();
        p.window = p.last;
        p.frames = 0;
        p.worst = Duration::ZERO;
    }
}

/// `YTM_FPS_DUMP=<file>`: append `epoch_ms,interval_us` for each window, so a
/// script can take exact percentiles inside one phase instead of whole windows.
fn dump_path() -> Option<&'static std::path::Path> {
    static PATH: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        let p = std::path::PathBuf::from(std::env::var("YTM_FPS_DUMP").ok().filter(|p| !p.is_empty())?);
        Some(if p.is_absolute() {
            p
        } else {
            std::env::var_os("YTM_SCRIPT_DIR").map_or(p.clone(), |d| std::path::Path::new(&d).join(p))
        })
    })
    .as_deref()
}

fn dump_samples(path: &std::path::Path, samples: &[(u64, Duration)]) {
    use std::io::Write as _;
    let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let _ = file.write_all(sample_csv(samples).as_bytes());
}

fn sample_csv(samples: &[(u64, Duration)]) -> String {
    let mut out = String::with_capacity(samples.len() * 22);
    for (epoch_ms, sample) in samples {
        out.push_str(&format!("{epoch_ms},{}\n", sample.as_micros()));
    }
    out
}

#[test]
fn frame_trace_retains_the_time_and_order_of_a_stall() {
    let samples = [(65, Duration::from_millis(65)), (82, Duration::from_millis(17))];
    assert_eq!(sample_csv(&samples), "65,65000\n82,17000\n");
}

#[test]
fn frame_percentiles_use_nearest_rank_even_for_short_windows() {
    let sorted: Vec<_> = (1..=101).map(Duration::from_micros).collect();
    assert_eq!(percentile(&sorted, 95), 96);
    assert_eq!(percentile(&sorted, 99), 100);
    assert_eq!(percentile(&sorted[..1], 50), 1);
}

/// Asks for the next frame `gap` after this one began. A delay given to egui counts from
/// the moment it's asked, partway through the frame, so a whole frame's work and the
/// drawing would add to it and miss the screen's refresh.
pub(super) fn repaint_after(ctx: &egui::Context, gap: Duration) {
    let began = STATE.lock().unwrap().as_ref().map_or_else(Instant::now, |p| p.last);
    ctx.request_repaint_after(gap.saturating_sub(began.elapsed()));
}
