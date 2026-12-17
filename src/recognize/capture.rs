//! Record the default Windows output through WASAPI loopback.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::Problem;

pub enum Event {
    /// The samples' rate, and how many channels the device had before they were folded to
    /// mono, before any.
    Rate(u32, usize),
    Audio(Vec<f32>),
    Failed(Problem),
}

pub type Tx = tokio::sync::mpsc::UnboundedSender<Event>;

/// Records until `stop`. Blocks: run it on a thread of its own.
pub fn record(stop: &AtomicBool, tx: &Tx) {
    if let Err(p) = run(stop, tx) {
        let _ = tx.send(Event::Failed(p));
    }
}

/// How often it looks at `stop`.
const TICK: Duration = Duration::from_millis(50);

fn run(stop: &AtomicBool, tx: &Tx) -> Result<(), Problem> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, SampleFormat, SizedSample};

    let device = cpal::default_host().default_output_device().ok_or(Problem::NoDevice)?;
    let config = device.default_output_config().map_err(|e| failed(e, Problem::NoDevice))?;
    // Canceled while the device took its time to answer.
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let channels = config.channels() as usize;
    log::info!("recognize: capturing {} Hz, {channels} channels, {}", config.sample_rate(), config.sample_format());
    let _ = tx.send(Event::Rate(config.sample_rate(), channels));

    fn build<T: SizedSample>(device: &cpal::Device, config: cpal::StreamConfig, channels: usize, tx: &Tx) -> Result<cpal::Stream, cpal::Error>
    where
        f32: FromSample<T>,
    {
        let (tx, lost) = (tx.clone(), tx.clone());
        let audio = move |data: &[T], _: &_| {
            let _ = tx.send(Event::Audio(mono(data, channels)));
        };
        // The device went away or changed format: this recording is over. Not a glitch, nor
        // the stream following a new default output.
        let err = move |e: cpal::Error| {
            use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
            if !matches!(e.kind(), Xrun | RealtimeDenied | DeviceChanged) {
                log::warn!("recognize: capture: {e}");
                let _ = lost.send(Event::Failed(Problem::DeviceChanged));
            }
        };
        device.build_input_stream(config, audio, err, None)
    }
    let c = config.config();
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, c, channels, tx),
        SampleFormat::I16 => build::<i16>(&device, c, channels, tx),
        SampleFormat::I32 => build::<i32>(&device, c, channels, tx),
        f => {
            log::warn!("recognize: can't record {f}");
            return Err(Problem::Unsupported);
        }
    }
    .map_err(|e| failed(e, Problem::Unsupported))?;
    stream.play().map_err(|e| failed(e, Problem::Unsupported))?;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(TICK);
    }
    Ok(())
}

fn failed(e: impl std::fmt::Display, p: Problem) -> Problem {
    log::warn!("recognize: capture: {e}");
    p
}

/// Interleaved frames as mono: the front left and right, which is where stereo music plays
/// on a surround output too (rodio's mono would keep the left alone).
fn mono<T: Copy>(data: &[T], channels: usize) -> Vec<f32>
where
    f32: cpal::FromSample<T>,
{
    use cpal::FromSample;
    match channels {
        0 => Vec::new(),
        1 => data.iter().map(|&s| f32::from_sample_(s)).collect(),
        n => data.chunks_exact(n).map(|f| (f32::from_sample_(f[0]) + f32::from_sample_(f[1])) / 2.0).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records a second of what plays (silence will do, but not on Windows, where WASAPI
    /// sends nothing for it), and stops when asked. Run alone:
    /// `cargo test --bin ytm-rs -- --ignored recognize::capture::tests::records --nocapture`
    #[test]
    #[ignore]
    fn records() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let recording = stop.clone();
        let t = std::thread::spawn(move || record(&recording, &tx));
        std::thread::sleep(Duration::from_secs(1));
        stop.store(true, Ordering::Relaxed);
        t.join().unwrap();
        let (mut rate, mut channels, mut samples) = (0, 0, 0);
        while let Ok(e) = rx.try_recv() {
            match e {
                Event::Rate(r, c) => (rate, channels) = (r, c),
                Event::Audio(a) => samples += a.len(),
                Event::Failed(p) => panic!("{p:?}"),
            }
        }
        println!("{samples} samples at {rate} Hz from {channels} channels");
        assert!(rate > 0 && samples as u32 > rate / 2, "{samples} samples at {rate} Hz");
    }

    #[test]
    fn mono_is_the_front_pair() {
        // 5.1: front left, front right, center, LFE, back left, back right.
        let frames = [0.2f32, 0.4, 0.9, 0.9, 0.9, 0.9, -0.2, 0.0, 0.0, 0.0, 0.0, 0.0];
        let m = mono(&frames, 6);
        assert_eq!(m.len(), 2);
        assert!((m[0] - 0.3).abs() < 1e-6 && (m[1] + 0.1).abs() < 1e-6);
        assert_eq!(mono(&[0.5f32, -0.5], 1), vec![0.5, -0.5]);
        assert!((mono(&[i16::MIN, i16::MIN], 2)[0] + 1.0).abs() < 1e-6);
    }
}
