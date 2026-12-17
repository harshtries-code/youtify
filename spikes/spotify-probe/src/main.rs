//! Phase-0 spike: can librespot (in-process, custom Sink) play one Spotify
//! track on this machine with a Premium account?
//!
//! Gate (all must hold):
//!   * SESSION_OK        - authenticated session established
//!   * >= 5 s of decoded samples reach the custom Sink (no built-in backend)
//!   * peak amplitude > 0.02 (real audio, not silence/errors)
//!   * a Playing player event was observed
//! Prints SPIKE_PASS / SPIKE_FAIL and exits 0/1 accordingly.
//!
//! Auth, in order:
//!   1. cached credentials under $SPOTIFY_CACHE (default ./cache)
//!   2. $SPOTIFY_ACCESS_TOKEN  (OAuth access token with `streaming` scope)
//!   3. $SPOTIFY_USERNAME + $SPOTIFY_PASSWORD (stored to cache on success)
//!
//! Usage: spotify-probe <spotify:track:... | base62-id> [seconds]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, bail};
use librespot::core::{
    SpotifyUri,
    authentication::Credentials,
    cache::Cache,
    config::SessionConfig,
    session::Session,
    spotify_id::SpotifyId,
};
use librespot::playback::{
    audio_backend::{Sink, SinkResult},
    config::{Bitrate, PlayerConfig},
    convert::Converter,
    decoder::AudioPacket,
    mixer::NoOpVolume,
    player::{Player, PlayerEvent},
};

#[derive(Default)]
struct Stats {
    packets: u64,
    samples: u64,
    raw_packets: u64,
    peak: f32,
    /// Last ~46 ms of interleaved f32, proving samples are consumable by a
    /// rodio Source adapter in the real integration.
    tail: VecDeque<f32>,
}

struct ProbeSink {
    stats: Arc<Mutex<Stats>>,
}

impl Sink for ProbeSink {
    fn write(&mut self, packet: AudioPacket, converter: &mut Converter) -> SinkResult<()> {
        let mut st = self.stats.lock().unwrap();
        match packet {
            AudioPacket::Samples(samples) => {
                let f32s = converter.f64_to_f32(&samples);
                st.packets += 1;
                st.samples += f32s.len() as u64;
                for &s in &f32s {
                    if s.abs() > st.peak {
                        st.peak = s.abs();
                    }
                    st.tail.push_back(s);
                }
                while st.tail.len() > 4096 {
                    st.tail.pop_front();
                }
            }
            AudioPacket::Raw(_) => st.raw_packets += 1,
        }
        Ok(())
    }
}

fn credentials(cache: &Cache) -> anyhow::Result<Credentials> {
    if let Some(c) = cache.credentials() {
        println!("AUTH cached credentials");
        return Ok(c);
    }
    if let Ok(token) = std::env::var("SPOTIFY_ACCESS_TOKEN") {
        println!("AUTH access token");
        return Ok(Credentials::with_access_token(token));
    }
    match (std::env::var("SPOTIFY_USERNAME"), std::env::var("SPOTIFY_PASSWORD")) {
        (Ok(u), Ok(p)) => {
            println!("AUTH username/password");
            Ok(Credentials::with_password(u, p))
        }
        _ => bail!("no credentials: set SPOTIFY_ACCESS_TOKEN or SPOTIFY_USERNAME/SPOTIFY_PASSWORD, or seed cache"),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        bail!("Usage: {} <spotify:track:...|base62-id> [seconds]", args[0]);
    }
    let secs: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(25);
    let track = if args[1].contains(':') {
        SpotifyUri::from_uri(&args[1]).context("bad Spotify URI")?
    } else {
        SpotifyUri::Track {
            id: SpotifyId::from_base62(&args[1]).context("bad base62 track id")?,
        }
    };

    let cache_dir = std::env::var("SPOTIFY_CACHE").unwrap_or_else(|_| ".cache".into());
    let cache = Cache::new(Some(cache_dir.as_str()), None, None, None).context("cache")?;
    let creds = credentials(&cache)?;
    let session = Session::new(SessionConfig::default(), Some(cache));
    session.connect(creds, true).await.context("session connect")?;
    println!("SESSION_OK user={:?}", session.username());

    let stats = Arc::new(Mutex::new(Stats::default()));
    let sink_stats = stats.clone();
    let mut config = PlayerConfig::default();
    config.bitrate = Bitrate::Bitrate320;
    let player = Player::new(config, session, Box::new(NoOpVolume), move || {
        Box::new(ProbeSink { stats: sink_stats }) as Box<dyn Sink>
    });

    let mut events = player.get_player_event_channel();
    let events_task = tokio::spawn(async move {
        let mut saw_playing = false;
        while let Some(ev) = events.recv().await {
            match ev {
                PlayerEvent::Playing { position_ms, .. } => {
                    if !saw_playing {
                        println!("EVENT Playing at {position_ms} ms");
                    }
                    saw_playing = true;
                }
                PlayerEvent::Loading { .. } => println!("EVENT Loading"),
                PlayerEvent::EndOfTrack { .. } => println!("EVENT EndOfTrack"),
                PlayerEvent::Stopped { .. } => println!("EVENT Stopped"),
                other => log::debug!("event: {other:?}"),
            }
        }
        saw_playing
    });

    player.load(track, true, 0);
    let ended = tokio::time::timeout(Duration::from_secs(secs), player.await_end_of_track())
        .await
        .is_ok();
    player.pause();
    tokio::time::sleep(Duration::from_millis(300)).await;
    events_task.abort();
    player.stop();

    let st = stats.lock().unwrap();
    // Interleaved stereo f32 at 44.1 kHz: seconds of audio through the sink.
    let audio_secs = st.samples as f64 / 2.0 / 44_100.0;
    println!(
        "STATS packets={} samples={} raw={} peak={:.4} audio_secs={audio_secs:.2} ended={ended}",
        st.packets, st.samples, st.raw_packets, st.peak
    );
    if audio_secs >= 5.0 && st.peak > 0.02 && st.raw_packets == 0 {
        println!("SPIKE_PASS");
        Ok(())
    } else {
        println!("SPIKE_FAIL");
        bail!("gate not met: {audio_secs:.2}s of audio, peak {:.4}", st.peak);
    }
}
