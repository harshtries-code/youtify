# Privacy

Youtify uses your accounts with individual services. Your profile can contain settings, thumbnails, logs, cached content, and browser sign-in data. Keep this directory private, especially when sharing logs or preparing a build.

## Playback and sign-in

- **Spotify Web Player** opens the official site inside a Windows WebView2 browser. Spotify and its service providers receive normal web requests. WebView2 keeps its own cookies and storage in `spotify-web` inside the current profile. Switching tabs or hiding the window does not sign you out. Use Spotify’s account menu to sign out.
- **Playback controls** use the browser’s audio state. While Spotify plays, Youtify reads the title and artist exposed by Media Session for the header, tray, and system controls. The app keeps these fields in memory. Song titles can appear on your device’s lock screen or notification area. The dock sends transport commands to the player on the Spotify origin only.
- **YouTube history** comes from the signed-in channel. When you enable saving plays in Playback settings, the app can send playback activity to YouTube. Hover previews are excluded. YouTube controls the resulting history and recommendations.

## Network services

- **YouTube, YouTube Music, and Google** (`music.youtube.com`, `youtube.com`, `youtubei.googleapis.com`, `googlevideo.com`, `googleusercontent.com`, `accounts.google.com`) for browsing, playback, likes, playlists, uploads and sign-in. Your sign-in cookie stays on your PC, in Credential Manager, Keychain or your keyring.
- **Lyrics cache** ([external Cloudflare Worker](assets/services.env)) is asked first for Better Lyrics' lyrics, and passes the request on to Better Lyrics (below) when it doesn't have them. It receives the song's YouTube ID, title, artist, album and length, and Cloudflare sees your IP address, which the cache uses only to limit requests. It keeps the lyrics it gets per song, not per user, and logs no IP addresses and no song names. If it can't be reached, there are no Better Lyrics for that song, and the app doesn't contact Better Lyrics' server itself (nor open a verification window) unless you set `YTM_LYRICS_DIRECT=1`.
- **Better Lyrics** (`lyrics.api.dacubeking.com`, which the lyrics cache asks for you, and `unison.betterlyrics.org`, which the app asks itself) receives the song's YouTube ID, title, artist, album and length to find synced lyrics, and the lyric lines when you turn on translation or romanization.
- **Google Translate** (`translate.googleapis.com`, `clients5.google.com`) receives lyric lines that Better Lyrics couldn't translate or romanize.
- **SponsorBlock** (`sponsor.ajay.app`) receives the first four characters of a hash of the video's ID, to find non-music parts of music videos to skip. It never sees which video is playing.
- **Last.fm** (`ws.audioscrobbler.com`), only after you connect your Last.fm account, receives the songs you play (title, artist, album and when you played them).
- **ListenBrainz** (`api.listenbrainz.org`, or the server you enter), only after you connect your ListenBrainz account, receives the songs you play (title, artist, album, length, YouTube Music link and when you played them).
- **Spotify transfer** (`spotify.com`), separately from the embedded player, to read the playlists you pick. Your Spotify sign-in stays on your PC. The transfer also downloads a public file from `code.thetadev.de` that it needs to read from Spotify.
- **Listen together** relay ([external Cloudflare Worker](assets/services.env)), only while you're in a room, receives the room code, the name you show in the room, the queue and the play state. No audio and no account details go through it. Room data is deleted when the room ends. The relay counts rooms and how many people are in each, with no names.
- **Shazam** (`amp.shazam.com`, run by Apple), only when you use **Recognize song** (experimental), receives a fingerprint of up to 12 seconds of what your computer is playing (the peaks of its sound, which can't be played back), with a random ID and a fixed placeholder location, not yours. The recording itself never leaves your computer. What Shazam names is then looked up on YouTube Music in a signed-out search, and opened as a search in the app, which is signed in like any other search you make.
- **GitHub** (`github.com`, `api.github.com`) for release metadata in builds with a configured update channel and to download `yt-dlp` when an age-restricted song is played on an account without Premium.
- **Discord**, through the Discord app on your PC, when **Show what I'm playing on Discord** is on.
- **AirPlay speakers on your local network**, only when **Settings › Playback › Find speakers on your network** is on: the app looks for them (mDNS), and the one you pick in Play on receives the music you play, the app's name and your PC's network address. Nothing leaves your local network.

Embedded sites operate under their own privacy policies. Their network behavior and storage can differ from the native app.
