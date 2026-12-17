# Project origins and credits

Youtify builds on [ytm-rs](https://github.com/grapedjuice/ytm-rs/tree/e91f1085c9b0141f7f14cd4c59c05a17235ae34c) and the work of its original author and contributors. The inherited music client, audio engine, lyrics, themes, and integrations are part of that history. This fork adds native YouTube views, a shared desktop shell, and an embedded Spotify Web Player on Windows.

The application is distributed under [GNU GPL version 3](LICENSE). Keep the license, source history, and third-party notices with the project. The third-party services in [the endpoint list](assets/services.env) operate independently of Youtify.

## Libraries and assets

Youtify remains GPL-3.0-only. The [Apache License 2.0](licenses/Apache-2.0.txt) applies to components offered under those terms, including Apache-licensed Rust dependencies. It does not replace the license of the application. Each dependency retains its own terms. The Windows preview includes a dependency inventory and available license texts. Before public distribution, provide the corresponding source and verify the provenance, build options and redistribution obligations of any bundled libmpv and codec binaries.

- [egui](https://github.com/emilk/egui) provides the interface. [rodio](https://github.com/RustAudio/rodio) and Symphonia handle audio. The Windows x64 build uses libmpv for video playback.
- YouTube Music browsing uses the service’s web interface. Signed-in stream handling uses the [EJS](https://github.com/yt-dlp/ejs) solver in QuickJS.
- The animated background is based on Kawarp from [Better Lyrics](https://github.com/better-lyrics). Individual community theme creators are credited in their presets.
- Audio fingerprinting includes code from [SongRec](https://github.com/marin-m/SongRec). The shared listening relay uses [workers-rs](https://github.com/cloudflare/workers-rs).
- Fonts include Inter, DM Sans, Google Sans Flex, Figtree, and Instrument Sans under the SIL Open Font License. Interface icons include Lucide.

The product names, artwork, and thumbnails in the preview screenshots belong to their respective owners.
