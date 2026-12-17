# Windows preview review · December 16, 2026

## Current Windows x64 player

There is one Windows x64 package. The default Cargo build includes libmpv. The software-only configuration remains an internal test target. Build the default release, stage `youtify.exe` and the matching `libmpv-2.dll` under `target/Youtify-Windows-current/Youtify`, then run `python scripts/package-preview.py`. The ZIP and checksum file are written beside that folder. Keep the unpacked files together.

A reported Watch freeze coincided with HTTP 403 errors on the video file while an independent audio stream continued. Previously the Watch player kept displaying the final texture after the video reader failed. It now stops that playback generation before attempting a replacement. The mpv path also tracks completed video renders separately from audio time. Three seconds without a render, with at least one second of clock advancement while actively playing, triggers recovery. Pause, seek and buffering suspend that check.

The player makes one attempt to load paired HLS video and AAC audio from the same manifest, resuming from the saved position. Available quality depends on the manifest. This can introduce a buffering pause. If no compatible replacement plays, the player stops and exposes retry on Watch. Hardware decode depends on the GPU and codec.

Run `scripts/test-video-continuity.ps1 -Executable <path>` normally and with `-Interrupt`. Both runs use a muted, signed-out native app. The latter masks render acknowledgments after six seconds to exercise the watchdog. It does not induce a server refusal. The checks compare pixels inside the picture across five intervals and verify decoder and clock activity.

### Verification of the current package

- Clippy passed with warnings denied. The shipping configuration passed 1,197 tests and the internal fallback passed 1,194. Each had 50 ignored tests.
- The uninterrupted continuity run reached 38.80 seconds. With render acknowledgments withheld from six seconds onward, the watchdog fired at 9.00 seconds. The replacement reported ready after 5.35 seconds and sought to 9.04 seconds. It decoded 1080p with AAC, reached 33.48 seconds and passed all five image comparisons.
- The quality test switched to 360p while paused at 7.04 seconds. The floating player test passed Back, a ten-second skip and restore with one HD load.
- These tests covered a public video in isolated profiles. The original account-specific failure and its exact network conditions were not reproduced. Audio was muted. No installer was signed or published.
- Earlier local dual-edition packages are retained under `target/retired-dual-previews`. The current ZIP includes one EXE, one matching DLL and the supporting files.

~~~text
70de3e05d6407ce2b0a59e6f653c70a8179ada1f1a963599caca09a81b5a787a  Youtify-Windows-x64.zip
68899fb4341f0ed6605762e8ea2cb72f75852782be8975f88b613152b4931418  Youtify/youtify.exe
432c283814a9c869bd6cbe19b52c70e8da01c5afdc2e0a329ad7fb4262848dee  Youtify/libmpv-2.dll
~~~

## Historical two-edition builds

The previous Windows workflow packaged x64 and ARM64. The current [release workflow](../.github/workflows/release.yml) targets x64 only. GitHub housekeeping jobs can still run on hosted runners independently of the app. Third-party libraries retain their own platform sources. Service requests retain the existing user-agent strings.

Local x64 builds use the same release overrides described below. Stage the two executables separately in the Standard and HD subfolders, with the matching libmpv DLL in HD. Run `python scripts/package-preview.py --output target/Youtify-Windows-only-x64` to create both unsigned archives and `SHA256SUMS.txt`. Keep all files together when extracting either edition.

- `bash scripts/verify.sh` passed both Clippy gates with warnings denied. Standard passed 1,193 tests and HD passed 1,195. Each skipped 50 ignored tests.
- The build guard rejected both unsupported target values in a direct build-script test. The nightly version tests and file coverage check passed. The Windows workflow matrix, artifact filters, and issue templates parsed correctly. Portable ZIP layout checks used placeholders for both architectures.
- HD passed `test-scroll.ps1`, `test-youtube-home.ps1`, `test-spotify-web.ps1 -LayoutFixture` and `test-desktop-shell.ps1 -TrayPreferences` in isolated profiles. Signed-out Home displayed three columns and a navigable Shorts shelf. The embedded browser fixture passed at three sizes. Both tray settings survived a restart.
- Standard also passed the wheel and touchpad stop check. ZIP contents matched staged files and all five SHA-256 values were independently verified.
- ARM64 execution, installer generation, signing, live Spotify account playback and GitHub-hosted release jobs were outside this run. Nothing was published.

### Windows-only SHA-256 values

~~~text
9f2f17522862e8f23ffd6167b674008a5a31c6812237a6e5c6bcdc0a4fff7dd6  Youtify-Standard-Windows-x64.zip
cd4dd8ce52856b38f5763c2536ac9d35922fa80983da201d3fa0c5990e4f28f2  Standard/youtify.exe
d5a5bfc43d592f519ff2d938f728d1455bdbeb2270a4f184d5318c8095f2437c  Youtify-HD-Windows-x64.zip
8b5b06195a1d15824928676e4ef023bb32c8b0d28f45df71b4d86ff5564e11a6  HD/youtify.exe
432c283814a9c869bd6cbe19b52c70e8da01c5afdc2e0a329ad7fb4262848dee  HD/libmpv-2.dll
~~~

## Earlier preview

**Earlier local test builds, Windows x64, unsigned.** The [README](../README.md) explains which edition to run. This review supersedes the executable in the earlier optimization report. No release was published.

## Build and packaging

The original handoff EXE and DLL hashes matched. Both replacement builds use Rust 1.95.0, MSVC x64 and the locked dependency graph. To limit build load on this computer, the release overrides were optimization level 2, 16 code generation units, LTO off and three Cargo jobs. The package folder is `target/Youtify-Windows-x64`.

| File | SHA-256 |
| --- | --- |
| HD/youtify.exe | `6937d12683e5addb5fdb6239c1e2b29c16ed5663bc156cc705704dc205eaae03` |
| HD/libmpv-2.dll | `432c283814a9c869bd6cbe19b52c70e8da01c5afdc2e0a329ad7fb4262848dee` |
| Standard/youtify.exe | `464816eaaaf10496f50f21797b6574152c62f5bd6f543168008a2071909898c2` |

The older previews were tested with separate stages for the two builds. Their original hashes are listed above for reference.

The only matching desktop shortcut found was for the separately installed upstream client. The two Youtify test shortcuts described in older notes were absent. Automated tests ran the staged EXEs directly in disposable profiles, including the `--youtube` launch route. No personal shortcut was changed.

After the automated runs, I opened the staged HD EXE on the desktop. Music restored a paused track. Signed-in YouTube Home showed two full rows of three videos and the start of the Shorts shelf. The Spotify tab showed a loading layout followed by the embedded signed-out player. Returning to YouTube restored the populated grid. I left that window open. No personal screenshots were saved to the repository.

## What changed

- The feed reuses column dimensions and skips layout and interaction for fully clipped Shorts shelves. The spacer preserves vertical position, including multi-row Shorts-only searches.
- Quality changes now bind external audio to the same mpv playlist entry as the video. Previously an asynchronous audio-add could run during replacement. URLs use byte-length quoting. A missing decoder property can trigger fallback, and late replies from another entry are ignored.
- The Spotify filter test now opens the tools that own that field. The web player remains the default Spotify surface.
- Frame traces preserve order and per-frame times. UI cost and interval logs share a monotonic clock. Input timing starts at injection and ends after a non-discarded UI pass. This does not measure photons on the display. The resource sampler separately measures WebView2 descendants and optional native GPU engine time. The idle gap calculation includes both ends of the quiet window.

## Repeated feed benchmark

I recomputed all five earlier pairs from raw UI samples. The 19.9% median paired improvement holds for that earlier build. The baseline and candidate medians were 1.499 and 1.200 ms. The median gain in mean UI work was 18.7%. Median absolute variation in the three old baseline pairs was 12.8%.

For a fresh comparison, A restored the original pre-optimization shelf code in a separate build with the corrected probes. B was the exact HD EXE above. Both used the same release settings, DLL, 1,200-card workload, 1,366 × 768 logical viewport and 60 Hz test cap. Each run used a clean profile. The primary measure was nearest-rank p95 UI work during 20 seconds of scrolling. The threshold was a 10% median paired decrease. All trials appear below in launch order.

| Trial | UI p95 ms | Frame interval p95 / p99 ms | Worst ms | Intervals >33.3 / >50 ms | Local tour ID prefix |
| --- | ---: | ---: | ---: | ---: | --- |
| 1A | 2.635 | 17.603 / 17.944 | 34.570 | 1 / 0 | e59e2344 |
| 1B | 1.777 | 17.587 / 18.050 | 60.156 | 2 / 1 | d727fc70 |
| 2B | 1.812 | 17.576 / 18.039 | 31.564 | 0 / 0 | b28f4615 |
| 2A | 2.118 | 17.566 / 17.788 | 37.559 | 1 / 0 | 96659d1c |
| 3A | 2.041 | 17.572 / 17.983 | 33.270 | 0 / 0 | 1599e9ba |
| 3B | 1.800 | 17.585 / 17.856 | 19.767 | 0 / 0 | 6e358d50 |

The paired reductions were 32.6%, 14.4% and 11.8%. The **median reduction was 14.4% in UI processing time**. Shelf work fell from 338–438 ms per run to 15–20 ms. Frame cadence stayed similar. There were two intervals over 33.3 ms on each side across roughly 3,490 intervals per side. The 60 ms gap was real. The UI passes immediately before and after cost 0.36 and 0.40 ms. Its cause remains unresolved and it did not repeat in the other two candidate runs.

All six runs delivered 350 of 350 wheel events, reached 13,360 points and held 8,810 points through stop and return. All six final screenshots were pixel-identical. Card calls ranged from 18,037 to 18,088. Texture uploads varied from 137 to 147 across runs. The matched 147-upload pair also improved. The wide 1,536 × 864 reduced-motion control had zero intervals over 33.3 ms out of 1,168 during scroll. See `target/review-pairs.log`, `review-wide.log` and the per-tour CSVs.

## Functional and resource checks

| Area | Evidence on this computer |
| --- | --- |
| Rust | Locked Clippy with warnings denied passed for both configurations. Standard passed 1,220 tests and HD passed 1,222. Each skipped 51 ignored tests. |
| Both EXEs | Scroll stop, populated signed-out Home, Spotify sizing, tray preference persistence and unknown-duration recovery passed. Standard used the local browser fixture. |
| HD video | Two 1080p to 360p switches confirmed the new picture size, an audio decoder on both loads and retained pause position. Back, seek by 10 seconds, restore and close reused one render target. |
| HD tab behavior | Music kept playing while switching between tabs. Starting video paused it. A simulated Spotify audio signal also paused Music. The live signed-out Web Player loaded at three widths. Eight native Spotify design and appearance combinations passed filter and return checks. |
| HD YouTube | Light and dark Home showed three columns, five visible Shorts and videos below. Two forward moves and a backward move worked. Refresh animation, offline recovery, mini-player and dock checks passed. |
| Live browser lifecycle | 574 samples over about 287 seconds, one controller, 30 shows and 30 hides. Native and browser private working sets dropped from about 149 + 330 MiB to 68 + 50 MiB while hidden. Combined private commit grew from about 672 to 714 MiB between early and late switch windows. This run cannot rule out longer-term growth. |
| Idle | About 51 seconds of CPU sampling per 60-second idle window gave 0.30% of one core on the YouTube fixture, 0.37% in Music, and 0.27% native plus 1.56% sampled browser CPU on the Spotify layout fixture. Child processes that start and exit between samples can be missed. |
| HD playback | The first muted 1080p run reported 4 drops over 77.68 seconds during compilation. A separate D3D11 copy-back run reported 6 drops over 77.52 seconds. Over its central 59.5 seconds the native process used about 26% of one CPU core, 315 MiB median private working set and 280 MiB median shared GPU memory. Decode engine time was 4.68% and 3D engine time 44.99%. The counters are separate and should not be summed. |

The local logs are `target/review-{functional,standard,spcheck,lifecycle,idle,sustained,gpu}.log` and `target/verification-final.log`. The long playback check is [reproducible](../scripts/test-sustained-playback.ps1). A Spotify account, audible quality, physical input latency, media keys and multi-hour stability remain unverified. No browser-versus-native resource comparison was performed.

## Before public distribution

Keep [GPL-3.0-only and the component notices](../NOTICE.md). Supply corresponding source and verify the exact libmpv and codec sources, licenses and build options. The inventory is a starting point for that review. Replace the independent relay and lyrics endpoints only once equivalent services are available. Keep invitation compatibility and attribution.

Windows is the only supported target. Linux and macOS are coming soon.
