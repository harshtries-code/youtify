# How Youtify works

Youtify runs one Rust desktop window. YouTube and YouTube Music use native egui views. On Windows, the Spotify tab hosts the official Web Player in a WebView2 child window. The selected tab and the player producing sound can be different.

## Window and navigation

[Service](src/service.rs) defines the tab order and the storage keys for service preferences. [The switcher](src/ui/service_bar.rs) positions the three buttons relative to the window. Its compact layout replaces text with icons. [Window motion](src/ui/window_motion.rs) interpolates the app's content bounds. Windows manages the outer window, snapping and the taskbar.

When a tab changes, [App::switch_service](src/ui/mod.rs) saves the outgoing search text and appearance, clears suggestions, suspends inactive requests and restores the destination's state. Window and tray preferences apply across services. The two YouTube views share a Google session. Spotify's browser profile lives under the active data directory.

## Playback

| Service | Entry points | What happens when you leave the tab |
| --- | --- | --- |
| YouTube | [Feed](src/ui/yt_feed.rs), [Shorts](src/ui/yt_shorts.rs), [player](src/ui/yt_player.rs) | An eligible watch session continues in the floating player when enabled. Pending streams and ineligible sessions stop. |
| YouTube Music | [Queue and playback](src/ui/playback.rs), [audio engine](src/audio.rs) | Music can continue with the queue intact. Starting another player pauses it. |
| Spotify | [Web Player](src/ui/spotify_web.rs), [Windows host](src/ui/spotify_web/host.rs) | The child hides and retains the session. A silent hidden child gets a low-memory request after 15 seconds. |

The Windows player uses libmpv for hardware and software decoding. The built-in [video reader](src/video.rs) also handles hover previews and fallback playback. See [building from source](CONTRIBUTING.md#building-from-source).

Spotify initializes asynchronously on first use. When the browser reports audible playback, Youtify pauses native playback and shows a green shortcut on the other tabs. Track details and controls depend on what the site exposes. When a native player takes over, Youtify mutes the browser and requests a pause. Browser audio can continue silently if the site ignores that request. [Playlist transfer](src/transfer/spotify.rs) has a separate sign-in and does not stream music.

[Desktop integrations](src/ui/integrations.rs) and the [tray menu](src/tray.rs) use the selected player for media commands and track labels. Minimize to tray and Close to tray are separate preferences. Quit exits the app.

## Test boundaries

Use a disposable data directory for [off-screen verification](CONTRIBUTING.md#verification). Keep browser profiles and personal captures out of packages. The [Windows test record](docs/windows-review.md) distinguishes real media playback, simulated browser events and live account checks. The [Spotify notes](docs/spotify-plan.md) cover navigation limits and remaining release checks.
