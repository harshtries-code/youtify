# Spotify Web Player experiment for Windows

This isolated Rust host opens the real [Spotify Web Player](https://open.spotify.com/) in a single WebView2 window. The main Youtify binary, its shortcut, profile and audio pipeline are unchanged. This is a local experiment. A working window does not establish permission to distribute a combined client.

## Run

In this directory on Windows x64 with Rust and the Edge WebView2 runtime installed, run the following in PowerShell 7.

```powershell
cargo build --locked --release
.\target\release\spotify-web-probe.exe --media-check
Start-Process -FilePath .\target\release\spotify-web-probe.exe -WindowStyle Hidden
```

The last command hides the launcher console. The player creates its own visible window. Top-level navigation is limited to HTTPS on open.spotify.com, accounts.spotify.com and www.spotify.com. Downloads and extra windows are disabled. Email login is the path to test. External identity providers can require a supported browser. Sign in only in Spotify's own form. Never provide credentials to a script or chat. WebView2 keeps its own site data under `%LOCALAPPDATA%\YoutifyWebProbe\Player`. The probe has no Spotify script injection or bridges into the page. It does not reuse a Brave or Youtify login.

## Measure

```powershell
.\measure.ps1 -Trials 2
# For a separately opened test player, sample counters only
.\measure.ps1 -ObserveSeconds 60
```

The first command runs the signed-out Home lifecycle test using the separate Benchmark profile. It does not log in. Each 68-second run hides at 26 s, requests WebView2 low memory mode, restores at 50 s and exits at 68 s. The second command observes one already-running interactive window without controlling playback. Use separate samples for silence and active playback. PowerShell prints the local CSV path. Keep raw test files under ignored `target`. Each observation includes Youtify separately if it is open.

## December 14, 2026 results

Windows x64, 12 logical processors, approximately 16 GB physical memory, WebView2 159.0.4402.55, Wry 0.58.2, winit 0.30.13. Requested client size 1366 × 768 physical pixels. Optimized executable SHA-256 `8DA19AE3F3C038FAE6BAD39D8E3F1A7216D605370C0D288407F165341798BC3C`. Local file `target/sample-9782f09aa50042efbb225db2f2e05a5c.csv`, 88 observations of each process tree.

| Spotify phase | First run private RAM | Repeat private RAM | First / repeat CPU median | First / repeat shared GPU allocation |
| --- | ---: | ---: | ---: | ---: |
| Visible, 10–25 seconds | 504 MiB | 446 MiB | 8.46% / 0.08% | 83 / 86 MiB |
| Hidden, 33–49 seconds | 358 MiB | 301 MiB | 1.93% / 0.00% | 55 / 56 MiB |
| Restored, 55–67 seconds | 427 MiB | 365 MiB | 1.17% / 0.13% | 108 / 101 MiB |

- Median process count was ten, including eight WebView2 processes. All identified WebView2 children of the second trial had exited on recheck. The highest sampled private working set was 520 MiB. Peak sampled CPU reached 19.68% during startup. The first run was still busy in the visible window. The second launch used the same cache.
- Navigation completion took 5.45 s and 1.49 s respectively. Neither is time to first audio. A separate eight-second interactive observation on the account screen saw roughly 290 MiB private working set.
- Private RAM is summed `WorkingSetPrivate` for the host and descendants, excluding shared pages. Private commit was 600 / 540 MiB when visible. Adding ordinary working sets counts shared pages multiple times. GPU counters include shared system allocations and should not be added to the RAM figures. CPU uses process time deltas divided by wall time and processor count. Very short-lived children can be missed. This measures the extra player process tree, not the cost of a complete integrated build.
- Youtify was already running in the background. Its total working set was about 148 MiB before and 131 MiB median during measurement, with about 121 MiB private commit. This is a different counter from the private RAM column.
- Both media capability queries on a separate local test page returned available. The page never requests a license. Checked real Home, restore, song search, alternate versions, the signed-out playback gate and the accounts.spotify.com email form. No account, full-track playback, media keys, restart persistence or background audio test has passed yet.
- The prototype passed locked release build, release tests, Clippy with warnings denied and formatting. No production build or distribution changes.

**Recommendation.** Load the browser on demand. Keep it alive during playback. Hiding alone retained more than 300 MiB in both runs, so release an inactive view after a short grace period if no playback, sign-in or pending edits need preservation. Measure cold restart cost and verify real Free playback before integration.

References include [Wry](https://docs.rs/wry/latest/wry/), [Microsoft's WebView2 performance guidance](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/performance), [Spotify browser support](https://support.spotify.com/in-en/article/web-player-help/) and the [Spotify developer policy](https://developer.spotify.com/personal/documentation/policy).
