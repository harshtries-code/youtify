# Project origins and credits

Youtify builds on [ytm-rs](https://github.com/grapedjuice/ytm-rs/tree/e91f1085c9b0141f7f14cd4c59c05a17235ae34c) and the work of its original author and contributors. The inherited music client, audio engine, lyrics, themes, and integrations are part of that history. This fork adds native YouTube views, a shared desktop shell, and an embedded Spotify Web Player on Windows.

The application is distributed under [GNU GPL version 3](LICENSE). Keep the license, source history, and third-party notices with the project. The third-party services in [the endpoint list](assets/services.env) operate independently of Youtify.

## Libraries and assets

Youtify remains GPL-3.0-only. The [Apache License 2.0](licenses/Apache-2.0.txt) applies to components offered under those terms, including Apache-licensed Rust dependencies. It does not replace the license of the application. Each dependency retains its own terms. Windows packages include a dependency inventory and available license texts in `THIRD-PARTY.txt`.

## Windows 0.4.2 source

- [Youtify source and build files](https://github.com/harshtries-code/youtify/tree/v0.4.2) and [source ZIP](https://github.com/harshtries-code/youtify/archive/refs/tags/v0.4.2.zip). Cargo.lock identifies the Rust dependencies. Use `cargo fetch --locked` to download their sources.
- The unmodified x64 `libmpv-2.dll` comes from [mpv-dev-x86_64-20261208-git-afd386480c.7z](https://github.com/shinchiro/mpv-winbuild-cmake/releases/tag/20261208). The [Windows build scripts and dependency recipes](https://github.com/shinchiro/mpv-winbuild-cmake/tree/75033c1e5b207aee88d0c44a5839331ba64dfb5d) include source locations, patches, options and instructions for fetching the packages with `ninja download`.
- [mpv source](https://github.com/mpv-player/mpv/tree/afd386480c27e8556e9fdef503a9ca82ab754d4f) and [FFmpeg source](https://github.com/FFmpeg/FFmpeg/tree/e2fd0aa0af777ea2ba64bcc2d574c890213d45fb) for the upstream release. See the respective COPYING and LICENSE files for component terms.

## Other credits

- [egui](https://github.com/emilk/egui) provides the interface. [rodio](https://github.com/RustAudio/rodio) and Symphonia handle audio. The Windows x64 build uses libmpv for video playback.
- YouTube Music browsing uses the service’s web interface. Signed-in stream handling uses the [EJS](https://github.com/yt-dlp/ejs) solver in QuickJS.
- The animated background is based on Kawarp from [Better Lyrics](https://github.com/better-lyrics). Individual community theme creators are credited in their presets.
- Audio fingerprinting includes code from [SongRec](https://github.com/marin-m/SongRec). The shared listening relay uses [workers-rs](https://github.com/cloudflare/workers-rs).
- Fonts include Inter, DM Sans, Google Sans Flex, Figtree, and Instrument Sans under the SIL Open Font License. Interface icons include Lucide.

The product names, artwork, and thumbnails in the preview screenshots belong to their respective owners.
