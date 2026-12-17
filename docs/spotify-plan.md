# Spotify in Youtify

**Current direction · December 15, 2026 · Windows x64**

The Windows Spotify tab loads the official Web Player as a child of Youtify on first use. It does not require a developer account or a Premium-only API setup. The site decides which content and controls the current account can use. The [isolated experiment](../spikes/spotify-web/README.md) is a benchmark only. The [verification record](windows-review.md) distinguishes live tests from outstanding checks. Public distribution of the combined client still needs review.

The native header provides history, reload, Home, playlist tools, app settings and service switching. WebView2 keeps its profile in the active Youtify data directory. Do not copy that profile into bug reports, test fixtures or release artifacts. The web player accepts top-level HTTPS navigation to open.spotify.com, accounts.spotify.com and www.spotify.com. Additional windows, third-party login redirects and downloads are blocked. Use Spotify's email sign-in. Plans and account management links in the transfer tools still use the system browser.

The first visit creates a WebView2 environment and controller asynchronously. Returning to the tab reuses the same child. A hidden, silent child gets a low memory request after a 15-second grace period.

### Playback across tabs

- Switching services keeps the current player active. When Spotify starts producing audio, Youtify pauses native playback, retains its queue, and hides the previous player's controls. A green shortcut on the other tabs returns to Spotify. Larger layouts include playback controls and the current track when available.
- While Spotify is audible, Youtify checks Media Session on the player origin for title and artist every three seconds. If these fields are unavailable, the label falls back to Spotify. A pause or gap between songs keeps the same player selected.
- The dock, tray, and media keys can request playback actions from Spotify's web controls. The site decides which actions are available. When native playback takes over, Youtify mutes the child and requests pause. Detached audio may continue silently. The speaker button hands audio back if needed.
- Verify full-song playback, switching in both directions, playback position and control availability with an authorized signed-in account. The isolated dock test supplies an audio signal and track label in memory. It cannot confirm those behaviors on a live account.

### Startup and visibility checks

The native header and a placeholder for the search, shelves and player render while the browser initializes. [WebView2 throttles hidden controllers](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2controller#get_isvisible). During startup the controller can render while its child window remains hidden behind the placeholder. Leaving the service or opening Settings hides both. Once the content is ready and the tab transition finishes, Youtify shows the child window without activating it.

During first navigation, the host checks for visible headings, decoded artwork, dialogs or alerts as soon as the response starts loading. The check runs at most once every 200 ms and returns a display state without text or account data. Other allowed origins, including the Spotify account page, wait for document parsing. A navigation change invalidates outstanding checks.

An empty shelf can have carousel arrows while the middle still contains a loader. A navigation button alone never qualifies as content. The host also accepts visible links to tracks, episodes, albums or playlists in the main area. After 12 seconds it accepts a visible sign-in form in a parsed page. An empty document keeps the placeholder and a slow-connection hint. Startup or a request with no response times out after 30 seconds. A document already loading gets up to 60 seconds. These timers pause when another tab or Settings hides the player. Reload restarts the pending navigation timer. Site response times and playback availability vary.

Run [the web player test](../scripts/test-spotify-web.ps1) and [the tab and dock test](../scripts/test-desktop-shell.ps1) from PowerShell with `-Executable` set to the Windows build. Each script creates a separate profile under `target` and uses the native app's off-screen input hooks. The web player test requests WebView2 previews only for that disposable run and compares them with the frame sizes. A native egui screenshot alone cannot show the browser's contents. Never run capture hooks with a personal profile.

Use `-SlowConnection` with the web player test to allow the full navigation timeout before resizing. On the desktop shell test the same flag gives Music and YouTube additional time to start streaming. For a repeatable geometry check, `-LayoutFixture` loads a labeled local page in the real child. Its arrow is visible immediately, and the heading appears after 14 seconds. The test checks the delay and all four corners in the three captures. The [switching test](../scripts/test-tab-resources.ps1) also accepts this flag. The local page cannot establish Spotify connectivity, sign-in or playback.

## Earlier Soloist proposal, deferred

Use two independent interfaces. Spotify Soloist renders the actual song on Windows. Rust sends the selected Spotify URI and receives playback events. The Spotify Web API supplies the account, catalog and library. It never supplies a full song file to Youtify. Keep the existing Rust/egui renderer. No browser engine, audio extraction or substitute recording.

**First proof** — In a personal test outside the combined app, pair one official Soloist device, play a known track and verify its identity, audible output, seek, pause and transfer from a phone. Then sign in separately for the catalog, find that recording by name, play its URI and prove that a save and a private playlist change appear in Spotify. Stop short of product integration until the distribution and mixed-service questions below have positive answers. Skip theme work throughout this proof.

## Current eligibility and action ledger

| Area | Evidence | Decision |
| --- | --- | --- |
| Current app | [Shell](../src/ui/shell.rs) clears `search_rect` on Spotify. [Browser](../src/ui/spotify.rs) uses 12 fixed playlist IDs, local filters, pasted links and external item destinations. The [dock](../src/ui/music_dock.rs) controls Music. | Retain local filters under explicit labels. Add a separate catalog field only when there is a catalog provider. Never identify the dock as Spotify while Music owns it. |
| Account | [Transfer reader](../src/transfer/spotify.rs) has an unofficial private read path. The signed-out Library prompt exists. | Keep out of the new authorization path. No reuse of browser sessions. A public playlist or transfer connection proves no Web API permissions. |
| Playback | Official Windows binary and its control interface verified below. No Spotify session, pair, device output or account edit was exercised. | First choice for a personal test is Soloist in persistent Connect mode. Second choice is Web API control of an already active device. Keep external links as the current product fallback. |
| Product | No Dashboard access, registered client, Soloist setup or mixed-service approval was demonstrated. | A personal experiment cannot establish release eligibility. Youtify still has no verified native Spotify playback, catalog search, OAuth or synchronized edits. |

### Access decision before integration

[Spotify's developer policy, section III](https://developer.spotify.com/personal/documentation/policy) prohibits combining other services' streams or content with Spotify and separately restricts recreating its core experience. The planned three-service client encounters both. Request a written decision covering the combined app, playback, catalog, account edits, branding and distribution. Standard Dashboard registration, process separation and a Premium plan do not resolve these restrictions. Without clearance, keep exact item links and Spotify's own client as the product path. Review existing unofficial reads separately before wider release. Preserve ads, plan limits and official billing.

The [December 8 announcement](https://developer.spotify.com/blog/2026-12-08-updates-to-spotify-for-developers) says updated terms apply to existing developers on January 7, 2027. Use the [current tier table](https://developer.spotify.com/personal/documentation/web-api/concepts/access-tiers) and actual Dashboard. Personal requires a Premium owner and allowlisted testers. The table describes owner plus five others while the announcement says five users. Start with one owner. Business for public distribution requires a registered business, verification and integration approval. The old 250,000 monthly user threshold is gone. Don't infer API rights from a successful login.

## What I tested

Read-only probes on December 14, 2026. No account data, installations or playback changes.

| Probe | Observed | What it proves |
| --- | --- | --- |
| [Spotify oEmbed](https://developer.spotify.com/personal/documentation/embeds/reference/oembed) for track `4uLU6hMCjMI75M1A2tKUQC` and playlist `37i9dQZF1DXcBWIGoYBM5M` | Both HTTP 200. Each iframe retained its exact ID. The responses contained a title, art and embed fields. | Public preview metadata works. No raw audio URL or playlist rows came back. |
| `GET /v1/search?q=rick%20astley&type=track&limit=1` without authorization | HTTP 401 | Catalog search needs authorization. An empty-result message here would be wrong. |
| Windows system media session manager | Enumeration succeeded. Zero Spotify candidates. No desktop installation detected in the usual locations or Store package list. | The OS bridge is available. Spotify transport, account identity and reference screens remain untested. |
| [Spotify's Windows archive](https://developer.spotify.com/personal/documentation/soloist/reference/downloads-and-updates) | 10,262,844 bytes compressed. Authenticode valid, Spotify AB. `soloist.exe` was 22,942,008 bytes. `--version`, `--help` and `ctl --help` all exited 0. | Version 2.0.0.26, build 20261214, windows/x86_64. File size says nothing about RAM or decoding cost. |
| `soloist ctl status` with an empty temporary data directory | Exit 2 with no running daemon | Show “Start Spotify Soloist” in the eligible test build. Don't prompt for a new account when the process is simply stopped. |

Executable SHA-256 `15695055B2E08AE608F4B006322C57F0968718B14C15A684D8E1955FFF890A2A`. This identifies only the tested build. The temporary files were removed. The shipped help and changelog support interactive `setup-api-key`, WASAPI device selection and Premium-only single-track mode. These details differ from parts of the [online CLI guide](https://developer.spotify.com/personal/documentation/soloist/reference/command-line). Check the installed version's help on every upgrade.

## Implementation order

### 1. Prove local music playback

1. Use the [official download](https://developer.spotify.com/personal/documentation/soloist/reference/downloads-and-updates) separately. Never bundle the executable. Verify the signer and version. Builds expire 90 days after build time. Exit 10 means update required. Each tester uses their own [Soloist setup](https://developer.spotify.com/personal/documentation/soloist/concepts/authentication). For the tested build, the user enters the key directly into Soloist's interactive setup. Keep it out of Youtify, arguments, logs and project files.
2. Run normal Connect mode with an explicit device name, a 256 MB cache cap and local control on `127.0.0.1:0`. The [WebSocket interface](https://developer.spotify.com/personal/documentation/soloist/reference/websocket-api) has no built-in authentication. Keep it loopback-only on a trusted machine, reject other endpoints, never proxy it through Youtify's remote server and disable it when unused. Use only documented endpoint files. Leave the session store entirely to Soloist.
3. Pair in Spotify's device picker on the same network. [Spotify's announcement](https://developer.spotify.com/blog/2026-08-13-introducing-spotify-soloist) allows Free and Premium listeners on an already configured receiver. Generating its setup key requires Premium. Test actual allowed actions per account. Single-track mode cannot serve as a persistent queue.
4. Before coding, use `ctl status`, `ctl play spotify:track:4uLU6hMCjMI75M1A2tKUQC`, `ctl now --json`, `ctl seek 30000`, `ctl pause` and `ctl queue 5` on a consenting test account. Compare the exact URI, selected device, clock and queue with Spotify. If unavailable in this market, explicitly choose an available test URI. Verify heard output separately. Pause and transfer back to the original device at the end.
5. In the allowed Rust prototype, one asynchronous WebSocket replaces spawning a process per click. `auth_state` distinguishes paired and active. Request `get_state` and `get_queue` after login and reconnection. Read `playback_state`, `position_sync`, track, volume, options, device and queue events. A command acknowledgment only confirms dispatch. Confirm a matching state change or time out and reconcile. Clear obsolete state on logout, replacement or restart.
6. Use presence of keys in `available_actions` for controls. Support play by track, playlist, episode or album URI, pause, next, previous, seek in milliseconds, volume 0–100 and shuffle. Disable the other repeat mode before enabling track or context repeat. Append only a track URI. Preserve duplicate queue entries and their source. Do not offer arbitrary queue reorder or removal without backend support. Freeze progress on pause or buffering, re-anchor on sync and clamp to duration. Unknown duration has no draggable seek bar.

**Pass** when play, seek, pause, resume, end, phone takeover, reconnection and a restricted item all display the observed device state. Simulate late events and disconnection in tests only. If the local receiver cannot run, test the separate Connect path below and record which device actually produced sound.

### 2. Link the listener's account

Register an eligible app with an explicit loopback redirect. Use [Authorization Code with PKCE](https://developer.spotify.com/personal/documentation/web-api/tutorials/user-authorization-with-pkce) in the system browser. Bind the listener first, use S256, validate single-use state, callback path and timeout. [Redirect rules](https://developer.spotify.com/personal/documentation/web-api/concepts/redirect_uri) allow a dynamic port for PKCE on a registered loopback path. Register a port with `127.0.0.1`, never `localhost`. Ship no client secret.

- Fetch [GET /me](https://developer.spotify.com/personal/documentation/web-api/reference/get-current-users-profile) before marking the account connected. Key state by `account_id`, use `id` for Spotify owner comparisons. Display name and photo can be absent. Never infer plan or market from locale or a missing field.
- Use the Windows credential store with separate profile and account keys. If unavailable use a memory-only session. Never fall back to the transfer reader or a plaintext file. Serialize refresh, honor returned expiry, retain the previous refresh token if a replacement is absent. [Dashboard refresh authorization lasts 180 days](https://developer.spotify.com/personal/documentation/web-api/concepts/refresh-tokens). Handle revocation and reauthorization.
- Increment an account generation on disconnect or switch. Cancel pending work, clear private views and ignore old completions. Soloist pairing has no verified Web API account identifier in its auth event. Show the library account and playback device separately. Never assume they belong to the same person. Require explicit selection before remote control or a write.
- Start with reads. Request [scopes](https://developer.spotify.com/personal/documentation/web-api/concepts/scopes) only for enabled actions. Exercise cancellation, wrong state, missing allowlist access, denied scopes and two accounts switching during a slow response. Test with a disposable account before real writes.

### 3. Find the exact song

The current field cannot search Spotify. [Spotify Search](https://support.spotify.com/us/article/search/) also offers profiles and lyric matching. The [Personal API search](https://developer.spotify.com/personal/documentation/web-api/reference/search) has seven item types. People and lyric matching need a separate route to Spotify.

| Surface | Behavior to implement |
| --- | --- |
| Header | Back, Forward, Home, global “Search Spotify”, account and devices. Ctrl+K focuses the field with a visible caret. Escape closes suggestions before clearing focus. Arrow keys navigate, Enter submits, clear restores discovery. Never show Google history here. |
| Search | For All, use one encoded `GET /search` with `type=track,artist,album,playlist`, `best_match=true` and `limit=5`. Render the optional top match once and group normal results. Chips select Songs, Artists, Albums, Playlists, Shows, Episodes and Audiobooks. Fetch spoken content on demand. Show Profiles as “Search profiles in Spotify”. [Spotify supports that filter](https://support.spotify.com/uk/article/follow-friends-manage-followers/). |
| Results | Debounce typing 300 ms. Use query, account and tab generation to discard stale pages. Page per type with offsets, maximum 10 per type per request, offset up to 1,000. Preserve Back scroll. Distinguish zero matches, unavailable territory, API denial, timeout and quota. Never fill unrelated results from history. |
| Song identity | Accept canonical links, localized links and Spotify URIs after strict host, type and ID checks. Select by returned Spotify URI. Preserve relinking information, album, explicit flag and all credited artists. Observe availability. Never replace a recording with a text match. |
| Library | Separate “Filter your library” from Search. Show Liked Songs and actual playlists, saved albums, artists, shows and episodes as permitted. Keep independent filter, sort and scroll. Link track, album, artist, cover, owner and row menu to their own actions. |
| Discovery | Label the existing fixed selection Featured. For approved accounts add [recent tracks](https://developer.spotify.com/personal/documentation/web-api/reference/get-recently-played) and [top items](https://developer.spotify.com/personal/documentation/web-api/reference/get-users-top-artists-and-tracks) with their read scopes. Keep Spotify's Home, mixes, radio and full listening history in Spotify. |

**Pass** when a short query, rapid replacement, nonsense query, accented artist, alternate recording, unavailable item, link paste and second results page select only the intended item. Compare a known track with Spotify and play its URI through step 1. Verify keyboard and mouse paths.

### 4. Prove real library and playlist writes

Paths below are relative to `https://api.spotify.com/v1`. Use the selected user's authorization. Enable writes only in an eligible application on explicit user action.

| Operation | Request and permission | Evidence before confirming |
| --- | --- | --- |
| Liked Songs | [GET /me/tracks](https://developer.spotify.com/personal/documentation/web-api/reference/get-users-saved-tracks), [GET /me/library/contains](https://developer.spotify.com/personal/documentation/web-api/reference/check-library-contains) with `user-library-read` | Read a page, check visible URIs in batches of at most 40. |
| Save or remove song | [PUT](https://developer.spotify.com/personal/documentation/web-api/reference/save-library-items) or [DELETE](https://developer.spotify.com/personal/documentation/web-api/reference/remove-library-items) `/me/library?uris=…` with `user-library-modify` | Reread membership and confirm in the official client. Update every occurrence of the URI. |
| Playlist list and detail | [GET /me/playlists](https://developer.spotify.com/personal/documentation/web-api/reference/get-a-list-of-current-users-playlists), [GET /playlists/{id}/items](https://developer.spotify.com/personal/documentation/web-api/reference/get-playlists-items). Request `playlist-read-private` and collaborative read only as needed. | Page through accessible lists. Spotify editorial items can return 404 even for a valid featured tile. Offer the exact Spotify link instead of reporting an empty list. |
| Create and add | [POST /me/playlists](https://developer.spotify.com/personal/documentation/web-api/reference/create-playlist) with explicit `public=false` and `playlist-modify-private`. [POST /playlists/{id}/items](https://developer.spotify.com/personal/documentation/web-api/reference/add-items-to-playlist) with up to 100 ordered URIs. | Keep the returned playlist ID and snapshot. Verify private visibility, position, duplicates and item count. Confirm on phone. Public or collaborative changes require separate permissions. |
| Edit | Validate role before rename, description, visibility, [reorder](https://developer.spotify.com/personal/documentation/web-api/reference/reorder-or-replace-playlists-items) or [remove](https://developer.spotify.com/personal/documentation/web-api/reference/remove-items-playlist). | Detect stale snapshots. Refetch and ask before overwriting another device's edits. Disable ambiguous duplicate removal if the API cannot target a specific occurrence. |

For a timed-out write, reread first. Never automatically repeat a create or append. Report confirmed batches and outstanding rows. After a test change on the phone, refresh and restart the desktop app to prove both directions. No tests against a listener's real collection without specific authorization.

Use the [December 2026 corrections](https://developer.spotify.com/personal/documentation/web-api/references/changes/december-2026) for accessible user playlists, restored multi-item reads and best match. [Current rate rules](https://developer.spotify.com/personal/documentation/web-api/concepts/rate-limits-personal) count multi-ID requests per item. On 429 with `QUOTA_EXCEEDED`, suspend that group until Retry-After and require manual retry. For ordinary throttling back off as directed and bound read retries. On 401 refresh once, on 403 explain permission or device limits. Preserve visible rows on transient errors.

### 5. Decide who owns the controls

Follow the [desktop layout](https://newsroom.spotify.com/2023-06-20/spotify-desktop-experience-redesign-your-library-now-playing-views-customize/) with a collapsible library, center detail area, optional Now Playing or queue panel, and bottom transport. At narrow widths replace the right panel with a drawer. Keep a single primary Play action and one live progress rail. Row selection must not start playback. Offer play, add to queue, save, add to playlist, artist, album and share link according to real capabilities.

- **Local receiver** — Subscribe to events, render progress from a monotonic clock and avoid per-frame requests. Tab switching does not stop music. Use the existing dock and Windows media dispatch only for the selected owner. Explicitly starting another source pauses the local owner first. If pause fails, surface the conflict. Never pause another person's phone automatically.
- **Remote Connect** — Use [devices](https://developer.spotify.com/personal/documentation/web-api/reference/get-a-users-available-devices), [player state](https://developer.spotify.com/personal/documentation/web-api/reference/get-information-about-the-users-current-playback), [transfer](https://developer.spotify.com/personal/documentation/web-api/reference/transfer-a-users-playback), [play](https://developer.spotify.com/personal/documentation/web-api/reference/start-a-users-playback) and [queue](https://developer.spotify.com/personal/documentation/web-api/reference/get-queue). Request `user-read-playback-state`, `user-modify-playback-state` and currently-playing access where required. Revalidate device IDs, restriction flags, volume support and allowed actions. Serialize transfer and play, verifying each. Premium is required for remote start and transfer. Zero devices gets an actionable picker. No active item means idle.
- **External links** — Keep “Open in Spotify” truthful. Launch success never starts Youtify's clock. No automatic playback claim, queue change or fabricated device.

## Settings and feature boundaries

| Page | Native controls when verified | Kept in Spotify |
| --- | --- | --- |
| Account | Connected account, granted permissions, switch, disconnect, reconnect and manage account links | Credentials, account recovery, privacy, billing, subscription changes and family controls |
| Devices and playback | Active device, explicit transfer, volume where supported, shuffle, repeat, queue, seek, local receiver status and reconnect | Smart Shuffle, autoplay configuration, playback rules and unsupported queue changes |
| Audio | Show output device or default. Soloist 2.0 supports a WASAPI output device on launch. A receiver change requires a confirmed restart. | Quality, normalization and loudness, EQ, crossfade, gapless, Automix and exclusive mode where offered. No documented Soloist WebSocket command changes these. |
| Library and storage | Filter, sort, bounded artwork cache, clear local artwork only, receiver cache cap if managed by the user | [Offline downloads](https://support.spotify.com/in-en/article/listen-offline/), DRM storage and local-file management |
| Display and accessibility | Existing appearance, motion, focus, keyboard help, compact controls and notifications | Lyrics, Canvas, videos, friends, messages, listening activity, Jam, Blend, full recommendations, private listening and content controls |
| Support | Connection state, version, expiry, last redacted error, retry, account and help links | Plan entitlements, ad delivery, eligibility and market-specific features |

[Spotify India audio settings](https://support.spotify.com/in-en/article/audio-quality/) vary by plan. Approximate lossy levels are 24, 96, 160 and 320 kbps where offered. Eligible lossless goes up to 24-bit/44.1 kHz FLAC. Web is AAC 128 or 256 kbps. These are service capabilities. Never label a stream with an unmeasured value. The receiver controls output. Check [normalization](https://support.spotify.com/au/article/volume-normalization/) and [transitions](https://support.spotify.com/ag/article/tracks-transitions/) on the playing device. Treat unavailable controls as unavailable. Refresh capabilities against official changes before each release.

## Other engineering options evaluated

| Method | Finding |
| --- | --- |
| [RSpotify](https://docs.rs/rspotify/latest/src/rspotify/clients/base.rs.html) | Rust Web API wrapper. Its [OAuth client](https://docs.rs/rspotify/latest/src/rspotify/clients/oauth.rs.html) includes current library operations. The inspected multi-search signature lacks a best-match option. Use the existing HTTP client for this small endpoint set. |
| [Web Playback SDK](https://developer.spotify.com/personal/documentation/web-playback-sdk) | Creates a Connect device in a supported browser with JavaScript and encrypted media. Premium, runtime and compatibility tradeoffs make this a poor fit for native Rust. |
| [Embeds](https://developer.spotify.com/personal/documentation/embeds/tutorials/troubleshooting) | Hosted player, sometimes preview-only. No native full-track guarantee. A web wrapper also requires a browser runtime. |
| [Windows media sessions](https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssession) | An explicitly selected published session can expose pause, timeline and seek. It cannot search, save, identify an account or select an arbitrary Spotify URI. Avoid generic media keys targeting the wrong service. |
| [Spicetify](https://github.com/spicetify/cli) and modified desktop clients | Customize an installed client. They depend on that client for music. Ad patches add no independent playback provider or authorized account interface. |
| [librespot](https://github.com/librespot-org/librespot), [ncspot](https://github.com/hrkfdn/ncspot), [spotify-player](https://github.com/aome510/spotify-player), [Psst](https://github.com/jpochyla/psst) | Rust receiver and player examples. Useful patterns include separating the queue, UI and playback events. Private protocol compatibility and account risk preclude adopting these engines. Librespot itself requires Premium. |
| [Spotube](https://github.com/team-spotube/spotube/releases) | Separate metadata and audio providers can resolve a different recording and listening history. Reject substitution for a Spotify playback claim. |
| [Mobile SDKs](https://developer.spotify.com/personal/documentation/android) and [commercial hardware](https://developer.spotify.com/partner/documentation/commercial-hardware/implementation) | Target other platforms or partner devices. Neither provides a public Rust Windows decoder. |

## Rust boundaries and release checks

Current project uses Rust 2024, egui/eframe 0.37.0, Tokio 1.53.2, reqwest 0.12.28, tokio-tungstenite 0.30.0, serde_json 1.0.151 and Windows keyring 3.6.3. Reuse these. Keep account, catalog and playback state independent. For an approved implementation use `src/spotify/{auth,api,library,soloist,connect}.rs` and keep [UI](../src/ui/spotify.rs), [header](../src/ui/shell.rs), [dock](../src/ui/music_dock.rs) and [OS keys](../src/media.rs) as consumers. One network task per live connection. Cancel hidden searches, retain a playing receiver, and never terminate an externally started player.

Test the service interfaces with redacted fixtures and record live checks separately. Compare Youtify alone, Youtify plus Soloist and the official client on this PC, measuring total process-tree private bytes, CPU, start-to-sound, seek recovery, tab latency and idle network activity. Use matching output, track and volume, cold and warm starts, five trials each. Report medians and worst results. No lightweight claim from executable size.

After implementation run locked build, Clippy with warnings denied and tests in default and internal fallback configurations. Check the optimized Windows app through its desktop shortcut with rollback preserved. Verify the changed screens at compact and regular sizes, both appearances, keyboard and reduced motion. Distinguish unit, live, blocked and skipped results. This research pass changed no runtime code and makes no parity claim.
