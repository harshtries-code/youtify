# Contributing to Youtify

Search existing issues before opening a new one. For a bug, include the service, Windows version, app version, steps, and expected and actual behavior. Remove private details from screenshots and logs. For sensitive issues follow [the security policy](SECURITY.md).

## Building from source

The [architecture guide](ARCHITECTURE.md) maps each service to its source files and explains how the players share the window and media controls.

On Windows, install the [Rust toolchain](https://rustup.rs/) with MSVC, Visual Studio C++ Build Tools, and a Windows SDK. The Spotify tab needs the Microsoft Edge WebView2 Runtime.

The Windows x64 build requires a matching libmpv import library and DLL. With 7-Zip on your PATH, run these commands from the repository root in developer PowerShell. They use the same archive as the Windows release.

~~~powershell
$archive = Join-Path $env:TEMP 'mpv-dev-20261208.7z'
Invoke-WebRequest 'https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261208/mpv-dev-x86_64-20261208-git-afd386480c.7z' -OutFile $archive
if ((Get-FileHash $archive).Hash -ne 'D538B2FA4CB23CCCBC8CACBA2971C6D44CE3B04087503A72EA9EAF3A8FEC256D') { throw 'Unexpected libmpv archive' }
7z x $archive -ospikes\mpv-probe\vendor\mpv-dev-x86_64
if ($LASTEXITCODE) { throw 'libmpv extraction failed' }
cargo build --locked --release
if ($LASTEXITCODE) { throw 'Build failed' }
Copy-Item -LiteralPath .\spikes\mpv-probe\vendor\mpv-dev-x86_64\libmpv-2.dll -Destination .\target\release\
.\target\release\youtify.exe
~~~

The app opens the last service unless you pick one in General settings. Use `--youtube` to open YouTube Home. For isolated testing, point `YOUTIFY_DATA_DIR` at a disposable folder before launching. Never commit that folder or share your build directory. Last.fm is off without your own `YTM_LASTFM_API_KEY` and `YTM_LASTFM_API_SECRET`. Build records can contain these values.

## Pull requests

- Keep each pull request focused on one change. Have at most two open at a time. Wait for one to merge or close before opening a third.
- Discuss large features and dependencies in an issue first. Check for existing work and recent changes.
- Write user-facing text in American English. Use `tr!` and [the English localization files](locales/en-US). See [translation notes](TRANSLATING.md).
- Include regression coverage and fill out [the pull request template](.github/pull_request_template.md). Describe the behavior you checked in the running app.
- Use the existing GPL-3.0 license and preserve [third-party notices](NOTICE.md).

## Verification

Before testing, check both feature configurations for stale playback state, duplicate controls, and different behavior across tabs. Use a fixture for each new response format. For UI changes, verify that the controls work in the running app and record evidence in the [Windows test notes](docs/windows-review.md) without account data. Keep the result of a simulated test separate from live playback checks.

```powershell
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Repeat both commands with `--no-default-features` for internal software fallback coverage. Package only the default build. [The verification script](scripts/verify.sh) runs both configurations in the documented Windows environment. Run the app after compiling. For an isolated off-screen check on Windows, use [the desktop shell test](scripts/test-desktop-shell.ps1) and [the WebView test](scripts/test-spotify-web.ps1) with the executable path. These checks do not sign in or establish playback quality.

## Platform support

This tree targets Windows only. Linux and macOS are coming soon. Build and test changes on Windows.
