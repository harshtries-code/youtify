# mpv spike (Phase 0 gate) — desktop only

Proves the YouTube high-quality path before any watch-page UI work:
libmpv hardware decode into our own egui **0.37** desktop window (the main
app's version), via the OpenGL render API into an egui texture.

This is a normal Windows desktop window — same egui/Glow stack as the main
app. There is no mobile variant of anything in this project.

## Result (2026-12-11, RTX 3050 Laptop)

Upstream `egui-mpv-glow` example (egui 0.33) played the test file, then
this port to egui 0.37 was built and run:

```
SPIKE_RESULT hwdec=nvdec peak_fps=61.7 last_fps=60.0 pos=11.87 dur=12.00 SPIKE_PASS
```

Overlay during playback showed `hwdec-current: nvdec`, 1920x1080, ~60 fps.
Gate criteria: `hwdec-current != "no"`, peak UI fps ≥ 55 while playing,
clean auto-exit at stream end.

## What the port changed vs upstream egui-mpv-glow 0.33

- egui/eframe/egui_glow/glow bumped 0.33→0.37 (glow 0.16→0.17).
- `CreationContext::get_proc_address` is now `Arc<dyn Fn>` — deref to
  `&dyn Fn` for `GpaContext` (`src/render.rs`).
- `eframe::App::update(ctx, frame)` → `ui(ui, frame)` in the spike harness.
- `hwdec` set to `auto-safe` at mpv init.
- Added `GetPropertyString` plumbing (omt client + advanced client) to
  read `hwdec-current`; note the value behind `MPV_FORMAT_STRING` event
  data is `char**` (`*(char **)data`), not `char*` — client.h spells it out.
- `libmpv-sys` uses **pregenerated bindings**, not `use-bindgen`
  (bindgen output was layout-wrong with libclang 23 here).

Vendored code in `src/` is MIT (egui-mpv-glow, Terrence Cole) — see
`src/LICENSE-MIT.upstream`. The harness + adaptations in this spike will
carry that attribution into the main app when integrated.

## Run it

Needs the mpv dev package in `vendor/mpv-dev-x86_64/` (`libmpv-2.dll`,
`libmpv.dll.a`, `include/mpv/*.h`) — gitignored because it is 111 MB of
binaries. It ships inside the egui-mpv-glow repo (`vendor/*.7z`, extract
with 7-Zip) or as an mpv-lib build from mpv.io.

Regenerate the test file (12 s, 1080p60 H.264 + tone):

```sh
ffmpeg -y -f lavfi -i "testsrc2=size=1920x1080:rate=60:duration=12" \
  -f lavfi -i "sine=frequency=440:sample_rate=44100:duration=12" \
  -c:v libx264 -pix_fmt yuv420p -preset veryfast -c:a aac -shortest \
  test-1080p60.mp4
cp vendor/mpv-dev-x86_64/libmpv-2.dll target/debug/
SPIKE_AUTOEXIT=1 ./target/debug/mpv-probe.exe test-1080p60.mp4  # paths per OS
```

Windows builds need the MSVC environment (see `references/windows-rust-build`
in the native-media-clients skill): MSVC `link.exe` ahead of MSYS's GNU
`link.exe`, plus `LIB` pointing at the MSVC/SDK x64 libs.
