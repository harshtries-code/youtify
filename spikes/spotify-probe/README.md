# Spotify spike (Phase 0 gate)

Proves the native-Rust Spotify path before any UI work is spent on it:
librespot session → load one track → **custom `Sink`** (no built-in audio
backend) receives decoded samples.

API verified against librespot 0.8.0 sources (`examples/play.rs`,
`playback/src/player.rs`, `playback/src/audio_backend/mod.rs`):
`Player::new(config, session, volume_getter, sink_builder)`,
`player.load(uri, play, 0)`, `PlayerEvent` channel, `Credentials::
with_access_token / with_password`, `Cache::credentials()`.

## Run

Needs a Spotify **Premium** account (librespot requirement) and an access
token with the `streaming` scope, or username/password:

```sh
cargo run --release -- spotify:track:<id> 25
# env: SPOTIFY_ACCESS_TOKEN=...  or  SPOTIFY_USERNAME=... SPOTIFY_PASSWORD=...
# env: SPOTIFY_CACHE=./cache    (cached credentials are reused after first login)
```

## Gate

`SESSION_OK`, ≥5 s of samples in the custom sink, peak > 0.02, no raw
packets → prints `SPIKE_PASS`. Anything else prints `SPIKE_FAIL` with the
measured numbers and exits non-zero; the fallback is then a spotifyd
subprocess behind the same player trait, decided before UI integration.

During the build there is no speaker output — samples are counted and
peak-tracked in the sink. Wiring that sink into the app's rodio chain is
Phase 3, after this gate passes.

## Dependency pinning (learned the hard way)

A fresh resolve currently breaks inside `librespot-core`'s build script
(two `vergen_lib` majors in one graph: trait mismatch in `build.rs`).
This spike therefore ships librespot's own `Cargo.lock` pins (copied from
the librespot repo at 0.8.0); cargo keeps them and only adds this crate.
When integrating into the main app, pin the same `vergen`/`vergen-lib`
versions in the main lockfile the same way instead of re-resolving.
Verified: `cargo check` passes in the project directory (2026-12-11);
the run itself still needs Premium credentials.
