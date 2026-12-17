//! Coarse cost counters for the isolated optimization harness (`YTM_PERF_LOG`).
//!
//! The UI thread records into a thread-local table and `pace::frame` drains it at
//! each five-second boundary. Disabled, `mark()` is one `OnceLock` read, so the
//! sampled paths pay nothing when the variable is absent.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub(super) const NAMES: [&str; 14] = [
    "ui",
    "logic",
    "input",
    "input.script",
    "input.wheel",
    "input.pace",
    "wait",
    "feed.group",
    "feed.shorts",
    "feed.card",
    "text",
    "text.rtl",
    "texture.new",
    "grain",
];

#[derive(Clone, Copy)]
pub(super) enum Bucket {
    Ui = 0,
    Logic = 1,
    Input = 2,
    Script = 3,
    Wheel = 4,
    PaceInput = 5,
    Wait = 6,
    Group = 7,
    Shorts = 8,
    Card = 9,
    Text = 10,
    Rtl = 11,
    Texture = 12,
    Grain = 13,
}

struct Totals {
    nanos: [u64; NAMES.len()],
    calls: [u64; NAMES.len()],
    bytes: [u64; NAMES.len()],
    /// Every drawn frame: wall clock (ms since the epoch) and total UI time. The
    /// primary metric's samples, and where the dump gets its timestamps.
    frames: Vec<(u64, u32)>,
}

impl Totals {
    const fn new() -> Self {
        Self { nanos: [0; NAMES.len()], calls: [0; NAMES.len()], bytes: [0; NAMES.len()], frames: Vec::new() }
    }
}

thread_local! {
    static TOTALS: RefCell<Totals> = const { RefCell::new(Totals::new()) };
}

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("YTM_PERF_LOG").is_some())
}

/// Whether the harness is recording: lets callers skip their own work entirely.
pub(super) fn on() -> bool {
    enabled()
}

/// Wall clock in milliseconds since the epoch, for lining frames up with script marks.
pub(super) fn epoch_ms() -> u64 {
    static ORIGIN: OnceLock<(Instant, u64)> = OnceLock::new();
    let (start, epoch) = ORIGIN.get_or_init(|| {
        let epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        (Instant::now(), epoch.as_millis() as u64)
    });
    epoch + start.elapsed().as_millis() as u64
}

/// Start of a timed section, or `None` when the harness is off.
pub(super) fn mark() -> Option<Instant> {
    enabled().then(Instant::now)
}

pub(super) fn add(bucket: Bucket, start: Option<Instant>) {
    add_bytes(bucket, start, 0);
}

pub(super) fn add_bytes(bucket: Bucket, start: Option<Instant>, bytes: u64) {
    let Some(start) = start else {
        return;
    };
    let ns = start.elapsed().as_nanos() as u64;
    TOTALS.with(|totals| {
        let mut totals = totals.borrow_mut();
        let i = bucket as usize;
        totals.nanos[i] += ns;
        totals.calls[i] += 1;
        totals.bytes[i] += bytes;
        if matches!(bucket, Bucket::Ui) {
            totals.frames.push((epoch_ms(), ns.min(u64::from(u32::MAX)) as u32));
        }
    });
}

/// Nearest-rank percentile of sorted samples, in microseconds.
fn percentile_us(sorted: &[u32], percent: usize) -> u32 {
    sorted[(sorted.len() * percent).div_ceil(100) - 1] / 1000
}

/// Log and clear one window: `name=nanoseconds/calls/bytes`, busiest first, then
/// the frame-time distribution the primary metric is read from.
pub(super) fn flush() {
    let (rows, frames) = TOTALS.with(|totals| {
        let mut totals = totals.borrow_mut();
        let rows: Vec<_> = (0..NAMES.len())
            .filter(|&i| totals.calls[i] > 0)
            .map(|i| (NAMES[i], totals.nanos[i], totals.calls[i], totals.bytes[i]))
            .collect();
        let frames = std::mem::take(&mut totals.frames);
        *totals = Totals::new();
        (rows, frames)
    });
    if rows.is_empty() {
        return;
    }
    let mut rows = rows;
    rows.sort_unstable_by_key(|&(_, ns, _, _)| std::cmp::Reverse(ns));
    let mut line = String::from("perf");
    for (name, ns, calls, bytes) in rows {
        line.push_str(&format!(" {name}={ns}/{calls}/{bytes}"));
    }
    log::info!("{line}");
    if frames.is_empty() {
        return;
    }
    let mut sorted: Vec<u32> = frames.iter().map(|(_, ns)| *ns).collect();
    sorted.sort_unstable();
    let mean = sorted.iter().map(|v| u64::from(*v)).sum::<u64>() / sorted.len() as u64;
    log::info!(
        "perf-frame n={} mean_us={} p50_us={} p95_us={} p99_us={} max_us={}",
        sorted.len(),
        mean / 1000,
        percentile_us(&sorted, 50),
        percentile_us(&sorted, 95),
        percentile_us(&sorted, 99),
        u64::from(*sorted.last().unwrap()) / 1000
    );
    // `YTM_PERF_DUMP=<file>`: `epoch_ms,ui_ns` per frame, so a script can take exact
    // percentiles inside one stage of the run.
    static DUMP: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    let path = DUMP.get_or_init(|| {
        let p = std::path::PathBuf::from(std::env::var("YTM_PERF_DUMP").ok().filter(|p| !p.is_empty())?);
        // A bare name lands in the tour's own folder, which only the harness knows.
        Some(if p.is_absolute() {
            p
        } else {
            std::env::var_os("YTM_SCRIPT_DIR").map_or(p.clone(), |d| std::path::Path::new(&d).join(p))
        })
    });
    if let Some(path) = path.as_deref() {
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let mut out = String::with_capacity(frames.len() * 16);
            for (at, ns) in &frames {
                out.push_str(&format!("{at},{ns}\n"));
            }
            let _ = file.write_all(out.as_bytes());
        }
    }
}
