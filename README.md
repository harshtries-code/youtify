<div align="center">
  <img src="assets/icon/icon.png" alt="" width="86">
  <h1>Youtify</h1>
  <p>Watch YouTube, listen to YouTube Music, and open Spotify in one Windows app.</p>
  <p><strong><a href="https://github.com/harshtries-code/youtify/releases/download/v0.4.2/youtify-setup-0.4.2.exe">Download for Windows x64</a></strong> &nbsp; · &nbsp; <a href="https://github.com/harshtries-code/youtify/releases/download/v0.4.2/youtify-portable-0.4.2.zip">Portable ZIP</a> &nbsp; · &nbsp; <a href="https://github.com/harshtries-code/youtify/releases/latest">Release notes and checksums</a></p>
  <p><strong>Windows only</strong> &nbsp; · &nbsp; <a href="#getting-started">Getting started</a> &nbsp; · &nbsp; <a href="#make-it-yours">Settings</a> &nbsp; · &nbsp; <a href="PRIVACY.md">Privacy</a></p>
  <p>Linux and macOS coming soon.</p>
</div>

![YouTube Home in Youtify with three columns of videos, topics, and a Shorts shelf](docs/readme/youtube.png)

## Three tabs, one player at a time

| YouTube | YouTube Music | Spotify |
| --- | --- | --- |
| Browse videos and Shorts, search by topic, and take a video with you in the mini player. | Build a queue, follow synced lyrics, and change the look of Now Playing. | Use the Spotify Web Player inside Youtify. Search, albums, playlists, and sign-in stay on Spotify. |

<table>
<tr><td width="50%"><a href="docs/readme/music.png"><img src="docs/readme/music.png" alt="YouTube Music recommendations and playback controls"></a></td><td width="50%"><a href="docs/readme/spotify.png"><img src="docs/readme/spotify.png" alt="Spotify Web Player content inside the Spotify tab"></a></td></tr>
<tr><td><strong>YouTube Music</strong> · Browse by mood</td><td><strong>Spotify</strong> · Embedded player view</td></tr>
</table>

## Getting started

**Windows 10 or 11, x64.** Both downloads include the same player and video decoder. The player uses hardware decoding when available and can decode in software.

- **Installer** — Run `youtify-setup-0.4.2.exe` and open Youtify from the Start menu.
- **Portable ZIP** — Extract the whole ZIP to a writable folder and open `youtify.exe`. Keep `libmpv-2.dll` and `portable.txt` beside it. The local `data` folder contains private settings and caches.

Version 0.4.2 is unsigned. Windows may show an unknown publisher warning. You can [check the SHA-256 digest](CODE_SIGNING.md) or [build from source](CONTRIBUTING.md#building-from-source).

Close any earlier copy before starting an update. Moving the program folder does not move your sign-ins. See the [Windows test results and known limits](docs/windows-review.md).

1. Choose a service at the top of the window. In a narrow window, hover over the icons to see their names.
2. Browse without signing in, or sign in to the service you want to use. Spotify opens its own sign-in page inside the app. Use email if a pop-up login is unavailable.
3. Start playback and switch tabs. When Spotify has the audio, the green shortcut takes you back to its player. A new song or video takes over playback.

Spotify requires the Microsoft Edge WebView2 Runtime on Windows. Spotify controls ads, playback availability, and plan limits. Playlist transfer uses a separate sign-in. [See what has been tested](docs/windows-review.md).

## Make it yours

- **Choose a starting tab** in Settings → General → Window, or have Youtify remember your last tab.
- **Keep listening in the background** with Minimize to tray or Close to tray in the same section. Right-click the tray icon for playback, Settings, or Quit.
- **Personalize YouTube** in Settings → Playback. Sending plays to YouTube watch history is optional and off by default. YouTube decides which activity affects recommendations.

Youtify is an independent project. YouTube, YouTube Music, and Spotify are services of their respective owners.

## License

You can use, fork, modify and share Youtify under the [GNU GPL v3](LICENSE). Keep the copyright and license notices. If you distribute a modified version, license it under GPL v3 and provide corresponding source for any binaries you share. See [third-party notices](NOTICE.md) for bundled components.

[Contribute](CONTRIBUTING.md) &nbsp; · &nbsp; [Report a security issue](SECURITY.md) &nbsp; · &nbsp; [Credits](NOTICE.md) &nbsp; · &nbsp; [GPL-3.0](LICENSE)
