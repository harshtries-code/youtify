//! Update Windows installations using a setup executable or a portable ZIP.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

const ALL_RELEASES: &str = concat!("https://api.github.com/repos/", env!("YOUTIFY_REPOSITORY"), "/releases");
pub const RELEASES: &str = concat!("https://github.com/", env!("YOUTIFY_REPOSITORY"), "/releases");
pub const HAS_REPOSITORY: bool = !env!("YOUTIFY_REPOSITORY").is_empty();

/// The first argument of the staged helper (see [`apply_main`]).
const APPLY_FLAG: &str = "--apply-update";
/// `--after=<pid>`: wait for that process to exit first (see [`wait_for_predecessor`]).
const AFTER_FLAG: &str = "--after=";
/// The staged helper, and the note it leaves when an install fails, in the updates folder.
const HELPER: &str = "update.exe";
const FAILED: &str = "install-failed.txt";

/// Release notes by version: `None` while fetching or when there are none.
type Notes = Arc<Mutex<std::collections::HashMap<String, Option<String>>>>;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Downloading { version: String, percent: u8 },
    /// `installer` is the setup exe, or for the portable build the new youtify.exe.
    Ready { version: String, installer: PathBuf },
    /// GitHub's API turned the check down for its rate limit, until then.
    RateLimited { until: Instant },
    Failed(String),
}

#[derive(Clone)]
pub struct Updater {
    state: Arc<Mutex<State>>,
    dir: PathBuf,
    wake: Arc<dyn Fn() + Send + Sync>,
    notes: Notes,
    /// Total downloads of every release asset: None until asked, Some(None) while fetching.
    downloads: Arc<Mutex<Option<Option<u64>>>>,
    /// The nightly channel, rather than stable.
    nightly: Arc<AtomicBool>,
}

/// What a nightly's version has between the base version and its build number.
const NIGHTLY: &str = "-nightly.";

/// The version this was built as: the release workflow's (`YTM_VERSION`), which for a
/// nightly is the version it leads up to with its build number
/// (`0.4.1-nightly.20261126` from Cargo.toml's 0.4.0), or Cargo.toml's.
pub fn build_version() -> String {
    option_env!("YTM_VERSION").filter(|v| !v.is_empty()).unwrap_or(env!("CARGO_PKG_VERSION")).to_owned()
}

pub fn current_version() -> String {
    std::env::var("YTM_UPDATE_AS").unwrap_or_else(|_| build_version())
}

/// Whether `version` is a nightly build's.
pub fn is_nightly(version: &str) -> bool {
    version.contains(NIGHTLY)
}

/// Which update channel to use at launch: the saved one, unless this is a nightly build
/// launched right after a stable one (replacing a stable package with a nightly leaves
/// `update_channel` as `"stable"` from the old copy, which would offer a downgrade).
pub fn launch_nightly(saved: Option<&str>, last_version: Option<&str>, current_version: &str) -> bool {
    let current_nightly = is_nightly(current_version);
    let Some(saved_nightly) = saved.map(|v| v == "nightly") else {
        return current_nightly;
    };
    if current_nightly && !saved_nightly && last_version.is_some_and(|v| !is_nightly(v)) {
        return true;
    }
    saved_nightly
}

/// Installed copies have an Inno Setup uninstaller beside the executable.
pub fn installed() -> bool {
    std::env::var_os("YTM_UPDATE_FORCE").is_some()
        || std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join("unins000.exe").exists())).unwrap_or(false)
}

fn asset_name(version: &str) -> String {
    windows_asset(version, portable_dir().is_some(), cfg!(target_arch = "aarch64"))
}

fn windows_asset(version: &str, portable: bool, arm64: bool) -> String {
    let suffix = if arm64 { "-arm64" } else { "" };
    if portable {
        format!("youtify-portable-{version}{suffix}.zip")
    } else {
        format!("youtify-setup-{version}{suffix}.exe")
    }
}

pub fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    dir.join("portable.txt").exists().then(|| dir.to_path_buf())
}

pub fn clean_portable() {
    if portable_dir().is_some()
        && let Ok(exe) = std::env::current_exe()
    {
        let _ = std::fs::remove_file(exe.with_extension("exe.old"));
        let _ = std::fs::remove_file(exe.with_extension("exe.new"));
    }
}

/// A relaunch (`--after=<pid>`) waits for the copy that started it to exit, so the two
/// never run at once. Before anything else, even the single-instance handoff.
pub fn wait_for_predecessor() {
    let pid = std::env::args_os().skip(1).find_map(|a| a.to_str()?.strip_prefix(AFTER_FLAG)?.parse().ok());
    if let Some(pid) = pid {
        wait_for_exit(pid);
    }
}

/// Start `exe` once this process has exited: it waits for this one
/// ([`wait_for_predecessor`]), so this process can take as long as it needs to close.
pub fn start_after_exit(exe: &Path) -> bool {
    start_after_exit_with_args(exe, &[])
}

/// Start again with extra arguments, after this process exits.
pub fn start_after_exit_with_args(exe: &Path, args: &[&str]) -> bool {
    let after = format!("{AFTER_FLAG}{}", std::process::id());
    spawn(Command::new(exe).arg(after).args(args))
}

/// Wait for process `pid` to exit, however long it takes: going ahead early would run
/// two copies at once (or hand off to one that's closing).
#[cfg(windows)]
fn wait_for_exit(pid: u32) {
    use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetProcessTimes, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: out-params of the right types, and a handle opened, waited on and closed
    // here. One that can't be opened belongs to a process that has already exited.
    unsafe {
        let started = |h: HANDLE| {
            let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
            let _ = GetProcessTimes(h, &mut created, &mut exited, &mut kernel, &mut user);
            (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)
        };
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            // One started after this process has the id only because ours has exited.
            if started(h) <= started(GetCurrentProcess()) {
                let _ = WaitForSingleObject(h, INFINITE);
            }
            let _ = CloseHandle(h);
        }
    }
}

/// The staged helper: when this process was started as one, apply the update and
/// return true (the caller exits). Arguments: the old process's id, the installer, the
/// folder to install to, `/ALLUSERS` or `/CURRENTUSER`, and `1` to start the app after.
pub fn apply_main() -> bool {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.first().is_none_or(|a| a != APPLY_FLAG) {
        return false;
    }
    #[cfg(windows)]
    if let [pid, installer, dir, scope, relaunch] = &args[1..] {
        wait_for_exit(pid.to_str().and_then(|p| p.parse().ok()).unwrap_or(0));
        let installer = Path::new(installer);
        let updates = installer.parent().unwrap_or(Path::new("."));
        let arg = |name: &str, value: &std::ffi::OsStr| {
            let mut a = OsString::from(name);
            a.push(value);
            a
        };
        let status = Command::new(installer)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
            .arg(scope)
            .arg(arg("/DIR=", dir.as_os_str()))
            .arg(arg("/LOG=", updates.join("install.log").as_os_str()))
            .status();
        // The next launch logs it (this process has no log of its own).
        let failed = match status {
            Ok(s) if s.success() => None,
            Ok(s) => Some(format!("the installer exited with {s}")),
            Err(e) => Some(format!("couldn't run the installer: {e}")),
        };
        if let Some(why) = failed {
            let _ = std::fs::write(updates.join(FAILED), why);
        }
        // Even after a failure: the installer rolls back, so the old version is still there.
        // After this helper exits, so the next launch can delete it.
        let exe = Path::new(dir).join("youtify.exe");
        if relaunch == "1" && exe.exists() {
            start_after_exit(&exe);
        }
    }
    true
}

/// Start a program that outlives this process; false if it couldn't be.
fn spawn(cmd: &mut Command) -> bool {
    cmd.stdin(std::process::Stdio::null());
    cmd.spawn().inspect_err(|e| log::warn!("update: couldn't start {}: {e}", cmd.get_program().display())).is_ok()
}

/// `a` is newer than `b` (dotted numeric versions, a leading "v" ignored). A nightly
/// (`0.4.1-nightly.20261126`) is named after the version it leads up to, so it's older
/// than that release and newer than any lower version; nightlies of a version go by
/// build. Nightlies before 0.4.1 were named after the release before them
/// (`0.4.0-nightly.20261125`, built after 0.4.0), so they count as before it now:
/// only copies from before this run them, and they go on to the newer names
/// (`0.4.1-nightly.*` is newer than them by the old order too).
///
/// 2.0.x was a joke between 0.3.4 and 0.4.0, so it counts as 0.3.4.x: 2.0.2
/// and the 2.0.3 that brings it back go on to 0.4.0, and nothing goes back to them.
/// A real 2.0 would have to skip to 2.1.
pub fn newer(a: &str, b: &str) -> bool {
    let nums = |s: &str| s.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let base = |s: &str| match nums(s).as_slice() {
        [2, 0, rest @ ..] => [0, 3, 4].iter().chain(rest).copied().collect(),
        n => n.to_vec(),
    };
    let parse = |v: &str| {
        let v = v.trim_start_matches('v');
        match v.split_once(NIGHTLY) {
            Some((b, build)) => (base(b), Some(nums(build))),
            None => (base(v), None),
        }
    };
    let cmp = |a: &[u64], b: &[u64]| {
        (0..a.len().max(b.len())).map(|i| a.get(i).copied().unwrap_or(0).cmp(&b.get(i).copied().unwrap_or(0))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
    };
    let (a, b) = (parse(a), parse(b));
    match cmp(&a.0, &b.0) {
        Ordering::Equal => match (a.1, b.1) {
            (Some(x), Some(y)) => cmp(&x, &y).is_gt(),
            (None, Some(_)) => true,
            _ => false,
        },
        o => o.is_gt(),
    }
}

/// The release to update to from what the feed returned: a single release, or the
/// list of them, from which the newest stable one, or on the nightly channel the newest
/// stable or nightly one. Other prereleases (test builds) are never picked.
fn pick_release(feed: serde_json::Value, nightly: bool) -> Option<serde_json::Value> {
    let serde_json::Value::Array(list) = feed else { return Some(feed) };
    let tag = |r: &serde_json::Value| r["tag_name"].as_str().unwrap_or_default().to_owned();
    list.into_iter()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false))
        .filter(|r| if r["prerelease"].as_bool().unwrap_or(false) { nightly && is_nightly(&tag(r)) } else { true })
        .reduce(|best, r| if newer(&tag(&r), &tag(&best)) { r } else { best })
}

/// Whether `tag` is the one to install over `current`: newer, or on the stable channel,
/// the stable release in place of a nightly build.
fn wanted(tag: &str, current: &str, nightly: bool) -> bool {
    newer(tag, current) || (!nightly && is_nightly(current) && !is_nightly(tag) && !tag.is_empty() && tag.trim_start_matches('v') != current)
}

impl Updater {
    pub fn new(data_dir: &Path, nightly: bool, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let dir = data_dir.join("updates");
        // What the last install's helper left behind.
        #[cfg(windows)]
        let _ = std::fs::remove_file(dir.join(HELPER));
        if let Ok(why) = std::fs::read_to_string(dir.join(FAILED)) {
            log::warn!("update: the last update didn't install: {why} (see {})", dir.join("install.log").display());
            let _ = std::fs::remove_file(dir.join(FAILED));
        }
        Self {
            state: Arc::new(Mutex::new(State::Idle)),
            dir,
            wake: Arc::new(wake),
            notes: Default::default(),
            downloads: Default::default(),
            nightly: Arc::new(AtomicBool::new(nightly)),
        }
    }

    /// Switch channel. What was found or downloaded for the other one is dropped; a
    /// check under way starts over on the new channel when it ends.
    pub fn set_nightly(&self, nightly: bool) {
        if self.nightly.swap(nightly, Relaxed) == nightly {
            return;
        }
        let mut state = self.state.lock().unwrap();
        if !matches!(*state, State::Checking | State::Downloading { .. }) {
            *state = State::Idle;
        }
        drop(state);
        (self.wake)();
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    fn set(&self, s: State) {
        *self.state.lock().unwrap() = s;
        (self.wake)();
    }

    /// Release notes (Markdown) for `version`, fetched in the background the first time
    /// they're asked for; `None` until they arrive, or if the release has none.
    pub fn notes(&self, version: &str) -> Option<String> {
        // No release channel of its own yet (see `check`): no notes to fetch.
        if !HAS_REPOSITORY { return None; }
        std::env::var_os("YTM_UPDATE_FEED")?;
        let version = version.trim_start_matches('v').to_owned();
        {
            let mut notes = self.notes.lock().unwrap();
            if let Some(n) = notes.get(&version) {
                return n.clone();
            }
            notes.insert(version.clone(), None);
        }
        let this = self.clone();
        std::thread::spawn(move || {
            let fetch = async {
                let http = client()?;
                let release: serde_json::Value = github_api(&http, &format!("{ALL_RELEASES}/tags/v{version}")).await?.json().await?;
                anyhow::Ok(release["body"].as_str().map(str::to_owned))
            };
            let body = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(rt) => rt.block_on(fetch).unwrap_or_else(|e| {
                    log::warn!("update: notes for {version}: {e:#}");
                    None
                }),
                Err(_) => None,
            };
            if body.is_some() {
                this.notes.lock().unwrap().insert(version.clone(), body);
                (this.wake)();
            }
        });
        None
    }

    /// How many times ytm-rs has been downloaded: every release asset's GitHub download
    /// count added up (installers, plus the copies the updater fetched). Fetched in the
    /// background the first time it's asked for; `None` until it arrives.
    pub fn downloads(&self) -> Option<u64> {
        // No release channel of its own yet (see `check`).
        if !HAS_REPOSITORY { return None; }
        std::env::var_os("YTM_UPDATE_FEED")?;
        {
            let mut d = self.downloads.lock().unwrap();
            if let Some(n) = *d {
                return n;
            }
            *d = Some(None);
        }
        let this = self.clone();
        std::thread::spawn(move || {
            let fetch = async {
                let http = client()?;
                let mut total = 0;
                for page in 1.. {
                    let releases: Vec<serde_json::Value> = github_api(&http, &format!("{ALL_RELEASES}?per_page=100&page={page}")).await?.json().await?;
                    total += releases.iter().flat_map(|r| r["assets"].as_array().into_iter().flatten()).filter_map(|a| a["download_count"].as_u64()).sum::<u64>();
                    if releases.len() < 100 {
                        break;
                    }
                }
                anyhow::Ok(total)
            };
            let total = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(anyhow::Error::from).and_then(|rt| rt.block_on(fetch));
            match total {
                Ok(n) => {
                    *this.downloads.lock().unwrap() = Some(Some(n));
                    (this.wake)();
                }
                Err(e) => log::warn!("update: download count: {e:#}"),
            }
        });
        None
    }

    /// Check for a newer release and download it, in the background.
    pub fn check(&self) {
        // This fork has no release channel of its own yet. Checking the
        // upstream releases above would download and install upstream
        // builds over this app, so the check stays off until the fork
        // publishes its own releases (repoint the constants, drop this).
        // The feed override below remains the dev/testing channel.
        if !HAS_REPOSITORY || std::env::var_os("YTM_UPDATE_FEED").is_none() {
            return;
        }
        if matches!(self.state(), State::Checking | State::Downloading { .. } | State::Ready { .. }) {
            return;
        }
        self.set(State::Checking);
        let this = self.clone();
        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(rt) => rt,
                Err(e) => return this.set(State::Failed(e.to_string())),
            };
            loop {
                let nightly = this.nightly.load(Relaxed);
                let result = rt.block_on(this.run(nightly));
                // The channel changed while this ran: check again on the new one.
                if this.nightly.load(Relaxed) != nightly {
                    continue;
                }
                match result {
                    Ok(s) => this.set(s),
                    Err(e) => match e.downcast_ref::<RateLimited>() {
                        Some(&RateLimited(until)) => {
                            log::warn!("update check: GitHub's rate limit, trying again in {}s", until.saturating_duration_since(Instant::now()).as_secs());
                            this.set(State::RateLimited { until });
                        }
                        None => {
                            log::warn!("update check failed: {e:#}");
                            this.set(State::Failed(format!("{e:#}")));
                        }
                    },
                }
                break;
            }
        });
    }

    async fn run(&self, nightly: bool) -> anyhow::Result<State> {
        let http = client()?;
        // The list, on stable too: GitHub's latest release is the one copies before 2.0.3
        // read, so it can stay the 2.0.3 that brings 2.0.2 back to 0.x while 0.x goes on.
        let feed = std::env::var("YTM_UPDATE_FEED").unwrap_or_else(|_| format!("{ALL_RELEASES}?per_page=30"));
        let feed: serde_json::Value = github_api(&http, &feed).await?.json().await?;
        let release = pick_release(feed, nightly).ok_or_else(|| anyhow::anyhow!("no releases found"))?;
        let tag = release["tag_name"].as_str().unwrap_or_default();
        if let Some(body) = release["body"].as_str() {
            self.notes.lock().unwrap().insert(tag.trim_start_matches('v').to_owned(), Some(body.to_owned()));
        }
        let current = current_version();
        if !wanted(tag, &current, nightly) {
            log::info!("update: {current} is current (latest {tag}, {} channel)", if nightly { "nightly" } else { "stable" });
            return Ok(State::UpToDate);
        }
        let version = tag.trim_start_matches('v').to_owned();
        let portable = portable_dir().is_some();
        let want = asset_name(&version);
        // A release published before its installer was built: nothing to install
        // yet, so this isn't an error. The next check picks it up.
        let Some(asset) = release["assets"].as_array().and_then(|a| a.iter().find(|x| x["name"] == want.as_str())) else {
            log::info!("update: release {tag} has no {want} yet");
            return Ok(State::UpToDate);
        };
        let url = asset["browser_download_url"].as_str().ok_or_else(|| anyhow::anyhow!("asset has no URL"))?;
        let size = asset["size"].as_u64().unwrap_or(0);
        std::fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(&want);
        if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(size) || size == 0 {
            log::info!("update: downloading {version} ({size} bytes)");
            self.set(State::Downloading { version: version.clone(), percent: 0 });
            let mut resp = http.get(url).send().await?.error_for_status()?;
            // Stream to a file beside, then rename, so a half-written file is never taken as ready.
            let part = path.with_extension("part");
            let mut file = std::io::BufWriter::new(std::fs::File::create(&part)?);
            let (mut got, mut shown) = (0u64, 0u8);
            while let Some(chunk) = resp.chunk().await? {
                std::io::Write::write_all(&mut file, &chunk)?;
                got += chunk.len() as u64;
                let percent = (got * 100).checked_div(size).map_or(0, |p| p.min(100) as u8);
                if percent != shown {
                    shown = percent;
                    self.set(State::Downloading { version: version.clone(), percent });
                }
            }
            std::io::Write::flush(&mut file)?;
            drop(file);
            if size > 0 && got != size {
                let _ = std::fs::remove_file(&part);
                anyhow::bail!("download incomplete ({got} of {size} bytes)");
            }
            std::fs::rename(&part, &path)?;
        }
        // Against the hash GitHub's API gives for the asset, a download kept from an
        // earlier check too: the right size doesn't say the file is the release's.
        match asset_sha256(asset) {
            Some(sum) => {
                let got = file_sha256(&path)?;
                if got != sum {
                    let _ = std::fs::remove_file(&path);
                    anyhow::bail!("{want}'s SHA-256 is {got}, not {sum}");
                }
            }
            None => log::warn!("update: release {tag} gives no SHA-256 for {want}, so it isn't checked"),
        }
        // Old downloads are no longer needed.
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p != path {
                    let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                }
            }
        }
        let unpacked = self.dir.join(format!("youtify-{version}"));
        let ready = if portable {
            unzip_exe(&path, &unpacked)?
        } else {
            path
        };
        log::info!("update: {version} ready at {}", ready.display());
        Ok(State::Ready { version, installer: ready })
    }

    /// Run the downloaded installer silently once this process has exited, then
    /// (if `relaunch`) start the updated app.
    pub fn install(&self, relaunch: bool) {
        let State::Ready { installer, .. } = self.state() else { return };
        let exe = std::env::current_exe().unwrap_or_default();
        if !self.apply(&installer, &exe, relaunch) && relaunch {
            // Nothing changed: start this version again.
            start_after_exit(&exe);
        }
    }

    #[cfg(windows)]
    fn apply(&self, installer: &Path, exe: &Path, relaunch: bool) -> bool {
        if portable_dir().is_some() {
            return swap_exe(installer, exe, relaunch);
        }
        // Update the copy that's running, where it is (an all-users install asks for
        // admin rights).
        let Some(dir) = exe.parent() else { return false };
        let scope = if all_users(dir) { "/ALLUSERS" } else { "/CURRENTUSER" };
        // A copy of this exe runs it, as this one can't be replaced while it runs.
        let helper = self.dir.join(HELPER);
        let mut cmd = Command::new(&helper);
        cmd.arg(APPLY_FLAG).arg(std::process::id().to_string()).arg(installer).arg(dir).arg(scope).arg(if relaunch { "1" } else { "0" });
        if std::env::var_os("YTM_UPDATE_DRYRUN").is_some() {
            log::info!("update (dry run): {cmd:?}");
            return true;
        }
        let _ = std::fs::remove_file(&helper);
        if let Err(e) = std::fs::copy(exe, &helper) {
            log::warn!("update: couldn't stage the updater: {e}");
            return false;
        }
        log::info!("update: installing {}", installer.display());
        spawn(&mut cmd)
    }
}

/// Whether the copy in `dir` is the all-users install: the installer records where it
/// put that one under HKLM (else it's under Program Files, where per-user ones aren't).
#[cfg(windows)]
fn all_users(dir: &Path) -> bool {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::w;
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: an out-buffer of the size passed; the strings are static. The key is the
    // installer's AppId.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{6E0B7C4A-2D1F-4C8E-9B3A-7F5D1E2A9C40}_is1"),
            w!("InstallLocation"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let recorded = String::from_utf16_lossy(&buf[..len]);
    let here = dir.to_string_lossy();
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
    (read.is_ok() && recorded.trim_end_matches('\\').eq_ignore_ascii_case(here.trim_end_matches('\\'))) || program_files.is_some_and(|p| dir.starts_with(p))
}

/// The portable update: Windows lets a running exe be renamed, so move this one aside
/// and put the new one in its place (the next launch deletes the old one). The new one
/// is copied beside it first, so the exe is only ever renamed: never missing or half
/// written.
#[cfg(windows)]
fn swap_exe(new: &Path, exe: &Path, relaunch: bool) -> bool {
    let (old, next) = (exe.with_extension("exe.old"), exe.with_extension("exe.new"));
    if std::env::var_os("YTM_UPDATE_DRYRUN").is_some() {
        log::info!("update (dry run): {} aside to {}, {} in its place", exe.display(), old.display(), new.display());
        return true;
    }
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::copy(new, &next) {
        let _ = std::fs::remove_file(&next);
        log::warn!("update: couldn't copy the new version: {e}");
        return false;
    }
    if let Err(e) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&next);
        log::warn!("update: couldn't move {} aside: {e}", exe.display());
        return false;
    }
    if let Err(e) = std::fs::rename(&next, exe) {
        let _ = std::fs::rename(&old, exe);
        let _ = std::fs::remove_file(&next);
        log::warn!("update: couldn't put the new version in place: {e}");
        return false;
    }
    log::info!("update: replaced {}", exe.display());
    if relaunch {
        start_after_exit(exe);
    }
    true
}

fn unzip_exe(zip: &Path, dir: &Path) -> anyhow::Result<PathBuf> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    #[cfg(windows)]
    let mut cmd = {
        let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        std::process::Command::new(system.join(r"System32\tar.exe"))
    };
    cmd.arg("-xf").arg(zip).arg("-C").arg(dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let status = cmd.status()?;
    #[cfg(windows)]
    let exe = dir.join("youtify.exe");
    anyhow::ensure!(status.success() && exe.exists(), "couldn't unpack {}", zip.display());
    Ok(exe)
}

/// A release asset's SHA-256 as GitHub's API gives it (`"digest": "sha256:<hex>"`), in
/// lowercase hex.
pub(crate) fn asset_sha256(asset: &serde_json::Value) -> Option<String> {
    asset["digest"].as_str()?.strip_prefix("sha256:").map(str::to_ascii_lowercase)
}

fn file_sha256(path: &Path) -> std::io::Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

/// GitHub's API turned a request down for its rate limit, until then.
#[derive(Debug)]
pub(crate) struct RateLimited(pub Instant);

impl std::fmt::Display for RateLimited {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("GitHub's rate limit")
    }
}

impl std::error::Error for RateLimited {}

/// A GitHub token for a higher API rate limit. Not `GITHUB_TOKEN`: plenty of people have
/// one of those set for other tools, with more access than this needs.
const TOKEN_VAR: &str = "YTM_GITHUB_TOKEN";

/// GET `url`, with the token in `YTM_GITHUB_TOKEN` if it's for GitHub's API (never for a
/// download or another feed). A refusal for the rate limit is a [`RateLimited`] error.
pub(crate) async fn github_api(http: &reqwest::Client, url: &str) -> anyhow::Result<reqwest::Response> {
    let token = std::env::var(TOKEN_VAR).ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty() && url.starts_with("https://api.github.com/"));
    let mut req = http.get(url).timeout(Duration::from_secs(60));
    if let Some(t) = &token {
        req = req.bearer_auth(t);
    }
    let resp = req.send().await?;
    let status = resp.status();
    if let Some(wait) = rate_limit_wait(status, resp.headers(), SystemTime::now()) {
        return Err(RateLimited(Instant::now() + wait).into());
    }
    if status == reqwest::StatusCode::UNAUTHORIZED && token.is_some() {
        anyhow::bail!("GitHub didn't accept the token in {TOKEN_VAR}");
    }
    // A secondary limit can come without its headers: the body says so.
    if status == reqwest::StatusCode::FORBIDDEN {
        if resp.text().await.unwrap_or_default().contains("rate limit") {
            return Err(RateLimited(Instant::now() + Duration::from_secs(60)).into());
        }
        anyhow::bail!("{status} from {url}");
    }
    Ok(resp.error_for_status()?)
}

/// How long until a refusal for GitHub's rate limit ends, if this is one: `retry-after`
/// for a secondary limit, else `x-ratelimit-reset` once `x-ratelimit-remaining` is 0,
/// else a minute for a 429. Between a minute and an hour, whatever the clocks say.
fn rate_limit_wait(status: reqwest::StatusCode, headers: &reqwest::header::HeaderMap, now: SystemTime) -> Option<Duration> {
    if !matches!(status.as_u16(), 403 | 429) {
        return None;
    }
    let num = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<u64>().ok();
    let wait = match num("retry-after") {
        Some(secs) => secs,
        None if num("x-ratelimit-remaining") == Some(0) => {
            num("x-ratelimit-reset").map_or(3600, |reset| reset.saturating_sub(now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()))
        }
        None if status == reqwest::StatusCode::TOO_MANY_REQUESTS => 60,
        None => return None,
    };
    Some(Duration::from_secs(wait.clamp(60, 3600)))
}

fn client() -> anyhow::Result<reqwest::Client> {
    Ok(crate::proxy::apply(reqwest::Client::builder()).user_agent(concat!("ytm-rs/", env!("CARGO_PKG_VERSION"))).connect_timeout(std::time::Duration::from_secs(10)).read_timeout(std::time::Duration::from_secs(30)).build()?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_update_assets_match_release_names() {
        for (portable, arm64, expected) in [
            (false, false, "youtify-setup-1.0.0.exe"),
            (true, false, "youtify-portable-1.0.0.zip"),
            (false, true, "youtify-setup-1.0.0-arm64.exe"),
            (true, true, "youtify-portable-1.0.0-arm64.zip"),
        ] {
            assert_eq!(super::windows_asset("1.0.0", portable, arm64), expected);
        }
    }

    use super::{asset_sha256, file_sha256, launch_nightly, newer, pick_release, rate_limit_wait, wanted};
    use reqwest::{StatusCode, header::HeaderMap};
    use serde_json::json;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn a_rate_limit_ends_when_github_says() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let headers = |pairs: &[(&'static str, &str)]| pairs.iter().map(|(k, v)| (reqwest::header::HeaderName::from_static(k), v.parse().unwrap())).collect::<HeaderMap>();
        let end = |status, pairs: &[(&'static str, &str)]| rate_limit_wait(status, &headers(pairs), now).map(|d| d.as_secs());
        let spent = [("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1000600")];
        assert_eq!(end(StatusCode::FORBIDDEN, &spent), Some(600));
        assert_eq!(end(StatusCode::TOO_MANY_REQUESTS, &[("retry-after", "120")]), Some(120));
        assert_eq!(end(StatusCode::TOO_MANY_REQUESTS, &[]), Some(60));
        // A reset already past (a clock off), or far off, stays between a minute and an hour.
        assert_eq!(end(StatusCode::FORBIDDEN, &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "999000")]), Some(60));
        assert_eq!(end(StatusCode::FORBIDDEN, &[("retry-after", "90000")]), Some(3600));
        // Another 403, or requests left: not by the headers (the body may still say so).
        assert_eq!(end(StatusCode::FORBIDDEN, &[]), None);
        assert_eq!(end(StatusCode::FORBIDDEN, &[("x-ratelimit-remaining", "12")]), None);
        assert_eq!(end(StatusCode::NOT_FOUND, &spent), None);
    }

    #[test]
    fn a_download_is_checked_against_the_assets_hash() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(asset_sha256(&json!({ "digest": format!("sha256:{}", abc.to_uppercase()) })).as_deref(), Some(abc));
        // Releases from before GitHub hashed assets, and another kind of hash.
        assert_eq!(asset_sha256(&json!({ "digest": null })), None);
        assert_eq!(asset_sha256(&json!({ "digest": "sha512:00" })), None);
        let file = std::env::temp_dir().join(format!("ytm-update-sum-{}", std::process::id()));
        std::fs::write(&file, "abc").unwrap();
        assert_eq!(file_sha256(&file).unwrap(), abc);
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn version_order() {
        assert!(newer("v0.2.8", "0.2.7"));
        assert!(newer("v0.10.0", "0.9.9"));
        assert!(newer("1.0", "0.99.99"));
        assert!(!newer("v0.2.7", "0.2.7"));
        assert!(!newer("v0.2.6", "0.2.7"));
        assert!(!newer("", "0.2.7"));
    }

    #[test]
    fn nightly_order() {
        // Before the version it leads up to, after the one before.
        assert!(newer("v0.4.1-nightly.20261126", "0.4.0"));
        assert!(!newer("v0.4.0", "0.4.1-nightly.20261126"));
        assert!(newer("v0.4.1", "0.4.1-nightly.20261126"));
        assert!(!newer("v0.4.1-nightly.20261126", "0.4.1"));
        assert!(newer("v0.4.1", "0.4.1-nightly.20261126.3"));
        // By build, then a second build the same day.
        assert!(newer("v0.4.1-nightly.20261127", "0.4.1-nightly.20261126"));
        assert!(newer("v0.4.1-nightly.20261126.2", "0.4.1-nightly.20261126"));
        assert!(newer("v0.4.1-nightly.20261126.10", "0.4.1-nightly.20261126.9"));
        assert!(newer("v0.4.1-nightly.20261127", "0.4.1-nightly.20261126.2"));
        assert!(!newer("v0.4.1-nightly.20261126", "0.4.1-nightly.20261126"));
        assert!(!newer("v0.4.1-nightly.20261126", "0.4.1-nightly.20261126.2"));
        // A higher version's nightly is newer, whatever the dates.
        assert!(newer("v0.5.0-nightly.20261101", "0.4.1-nightly.20261130"));
        assert!(newer("v0.5.0-nightly.20261101", "0.4.1"));
        assert!(!newer("v0.4.1", "0.5.0-nightly.20261101"));
        // The old naming (after 0.4.0) counts as before 0.4.0 now, and before any newly named one.
        assert!(newer("v0.4.1-nightly.20261126", "0.4.0-nightly.20261126"));
        assert!(newer("v0.4.0", "0.4.0-nightly.20261126"));
    }

    /// 2.0.x counts as 0.3.4.x: 2.0.2 and 2.0.3 go on to 0.4.x and its nightlies, and
    /// nothing goes back to them.
    #[test]
    fn two_point_oh() {
        for v in ["2.0.2", "2.0.3", "2.0.2-nightly.20261124"] {
            for later in ["v0.4.0", "v0.4.1-nightly.20261126", "v0.4.1", "v0.5.0-nightly.20261201"] {
                assert!(newer(later, v), "{later} over {v}");
                assert!(!newer(&format!("v{v}"), later.trim_start_matches('v')), "{v} over {later}");
            }
        }
        assert!(newer("v2.0.3", "2.0.2"));
        assert!(newer("v2.0.2", "0.3.4"));
        assert!(wanted("v0.4.1-nightly.20261126", "2.0.2", true));
        assert!(wanted("v0.4.0", "2.0.3", false));
        assert!(!wanted("v2.0.3", "0.4.1-nightly.20261126", true));
    }

    fn release(tag: &str, prerelease: bool) -> serde_json::Value {
        json!({ "tag_name": tag, "prerelease": prerelease, "draft": false })
    }

    /// What the feed would list, newest first: `extra`, then the releases up to now, with
    /// nightlies of the old naming, a test build and a draft.
    fn feed(extra: &[serde_json::Value]) -> serde_json::Value {
        let mut list = extra.to_vec();
        list.extend([
            release("test-tray-1", true),
            json!({ "tag_name": "v9.9.9", "prerelease": false, "draft": true }),
            release("v0.4.0-nightly.20261126", true),
            release("v0.4.0-nightly.20261125", true),
            release("v0.4.0", false),
            release("v2.0.3", false),
            release("v2.0.2-nightly.20261124", true),
            release("v2.0.2", false),
            release("v0.3.4-nightly.20261122", true),
            release("v0.3.4", false),
        ]);
        serde_json::Value::Array(list)
    }

    /// The release a copy on `current` would install from `feed`, if any.
    fn update(feed: &serde_json::Value, current: &str, nightly: bool) -> Option<String> {
        let tag = pick_release(feed.clone(), nightly)?["tag_name"].as_str()?.to_owned();
        wanted(&tag, current, nightly).then_some(tag)
    }

    #[test]
    fn channels() {
        let none = feed(&[]);
        // Stable never offers a nightly, a test build or a draft, nor goes back to 2.0.x.
        assert_eq!(pick_release(none.clone(), false).unwrap()["tag_name"], "v0.4.0");
        assert_eq!(update(&none, "0.4.0", false), None);
        // Until the first newly named nightly, the nightly channel has nothing over 0.4.0.
        assert_eq!(update(&none, "0.4.0", true), None);

        let one = feed(&[release("v0.4.1-nightly.20261127", true)]);
        assert_eq!(update(&one, "0.4.0", false), None);
        assert_eq!(update(&one, "0.4.0", true).as_deref(), Some("v0.4.1-nightly.20261127"));
        // From the old naming.
        assert_eq!(update(&one, "0.4.0-nightly.20261126", true).as_deref(), Some("v0.4.1-nightly.20261127"));
        assert_eq!(update(&one, "0.4.1-nightly.20261127", true), None);

        // A later day, and a second build the same day.
        let two = feed(&[release("v0.4.1-nightly.20261128", true), release("v0.4.1-nightly.20261127", true)]);
        assert_eq!(update(&two, "0.4.1-nightly.20261127", true).as_deref(), Some("v0.4.1-nightly.20261128"));
        let same_day = feed(&[release("v0.4.1-nightly.20261127.2", true), release("v0.4.1-nightly.20261127", true)]);
        assert_eq!(update(&same_day, "0.4.1-nightly.20261127", true).as_deref(), Some("v0.4.1-nightly.20261127.2"));
        assert_eq!(update(&same_day, "0.4.1-nightly.20261127.2", true), None);

        // 0.4.1 is released: nightly users get it, over its own nightlies still listed.
        let released = feed(&[release("v0.4.1", false), release("v0.4.1-nightly.20261128", true), release("v0.4.1-nightly.20261127", true)]);
        assert_eq!(pick_release(released.clone(), true).unwrap()["tag_name"], "v0.4.1");
        assert_eq!(update(&released, "0.4.1-nightly.20261128", true).as_deref(), Some("v0.4.1"));
        assert_eq!(update(&released, "0.4.1", true), None);
        assert_eq!(update(&released, "0.4.0", false).as_deref(), Some("v0.4.1"));
        // And then the next patch's nightlies.
        let next = feed(&[release("v0.4.2-nightly.20261130", true), release("v0.4.1", false), release("v0.4.1-nightly.20261128", true)]);
        assert_eq!(update(&next, "0.4.1", true).as_deref(), Some("v0.4.2-nightly.20261130"));
        assert_eq!(update(&next, "0.4.1-nightly.20261128", true).as_deref(), Some("v0.4.2-nightly.20261130"));
        assert_eq!(update(&next, "0.4.1", false), None);

        // Bumped by hand to 0.5.0: its nightlies go after 0.4.1's.
        let minor = feed(&[release("v0.5.0-nightly.20261201", true), release("v0.4.1-nightly.20261130", true)]);
        assert_eq!(update(&minor, "0.4.1-nightly.20261130", true).as_deref(), Some("v0.5.0-nightly.20261201"));
        let minor_out = feed(&[release("v0.5.0", false), release("v0.5.0-nightly.20261201", true)]);
        assert_eq!(update(&minor_out, "0.5.0-nightly.20261201", true).as_deref(), Some("v0.5.0"));
        assert_eq!(update(&minor_out, "0.4.1-nightly.20261130", true).as_deref(), Some("v0.5.0"));

        // Never back from a newly named nightly to 0.4.0 or an old-named one.
        assert_eq!(update(&none, "0.4.1-nightly.20261127", true), None);
        assert!(!wanted("v0.4.0-nightly.20261126", "0.4.1-nightly.20261127", true));
        assert!(!wanted("v0.4.0", "0.4.1-nightly.20261127", true));
    }

    /// Back on stable from a nightly: the latest stable release, though older, once.
    #[test]
    fn nightly_back_to_stable() {
        let f = feed(&[release("v0.4.1-nightly.20261127", true)]);
        assert_eq!(update(&f, "0.4.1-nightly.20261127", false).as_deref(), Some("v0.4.0"));
        // Then stays there: no loop between them.
        assert_eq!(update(&f, "0.4.0", false), None);
        // An old-named nightly too.
        assert_eq!(update(&f, "0.4.0-nightly.20261126", false).as_deref(), Some("v0.4.0"));
        // Once its version is out, that's the one.
        let released = feed(&[release("v0.4.1", false), release("v0.4.1-nightly.20261127", true)]);
        assert_eq!(update(&released, "0.4.1-nightly.20261127", false).as_deref(), Some("v0.4.1"));
        assert_eq!(update(&released, "0.4.1", false), None);
    }

    #[test]
    fn launch_channel_after_manual_nightly_install() {
        // Fresh installs follow the build's own channel.
        assert!(!launch_nightly(None, None, "0.4.1"));
        assert!(launch_nightly(None, None, "0.4.2-nightly.20261209"));

        // Replacing a stable package with a nightly: the old copy saved "stable", so stay on nightly.
        assert!(launch_nightly(Some("stable"), Some("0.4.1"), "0.4.2-nightly.20261209"));

        // Explicitly switching from nightly back to stable in Settings stays stable across relaunch.
        assert!(!launch_nightly(Some("stable"), Some("0.4.2-nightly.20261209"), "0.4.2-nightly.20261209"));

        // Explicitly switching from stable to nightly in Settings stays nightly across relaunch.
        assert!(launch_nightly(Some("nightly"), Some("0.4.1"), "0.4.1"));

        // A nightly user updated to a stable release stays on nightly for the next nightly.
        assert!(launch_nightly(Some("nightly"), Some("0.4.1-nightly.20261128"), "0.4.1"));

    }

    /// The updater as copies up to now have it (the order before nightlies were named
    /// after the next version): what they install from the feed now.
    mod before {
        use super::super::{NIGHTLY, is_nightly};
        use super::{feed, release};
        use std::cmp::Ordering;

        fn newer(a: &str, b: &str) -> bool {
            let nums = |s: &str| s.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
            let base = |s: &str| match nums(s).as_slice() {
                [2, 0, rest @ ..] => [0, 3, 4].iter().chain(rest).copied().collect(),
                n => n.to_vec(),
            };
            let parse = |v: &str| {
                let v = v.trim_start_matches('v');
                match v.split_once(NIGHTLY) {
                    Some((b, build)) => (base(b), Some(nums(build))),
                    None => (base(v), None),
                }
            };
            let cmp = |a: &[u64], b: &[u64]| {
                (0..a.len().max(b.len())).map(|i| a.get(i).copied().unwrap_or(0).cmp(&b.get(i).copied().unwrap_or(0))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
            };
            let (a, b) = (parse(a), parse(b));
            match cmp(&a.0, &b.0) {
                Ordering::Equal => match (a.1, b.1) {
                    (Some(x), Some(y)) => cmp(&x, &y).is_gt(),
                    (Some(_), None) => true,
                    _ => false,
                },
                o => o.is_gt(),
            }
        }

        fn pick_release(feed: serde_json::Value, nightly: bool) -> Option<serde_json::Value> {
            let serde_json::Value::Array(list) = feed else { return Some(feed) };
            let tag = |r: &serde_json::Value| r["tag_name"].as_str().unwrap_or_default().to_owned();
            list.into_iter()
                .filter(|r| !r["draft"].as_bool().unwrap_or(false))
                .filter(|r| if r["prerelease"].as_bool().unwrap_or(false) { nightly && is_nightly(&tag(r)) } else { true })
                .reduce(|best, r| if newer(&tag(&r), &tag(&best)) { r } else { best })
        }

        fn wanted(tag: &str, current: &str, nightly: bool) -> bool {
            newer(tag, current) || (!nightly && is_nightly(current) && !is_nightly(tag) && !tag.is_empty() && tag.trim_start_matches('v') != current)
        }

        fn update(feed: &serde_json::Value, current: &str, nightly: bool) -> Option<String> {
            let tag = pick_release(feed.clone(), nightly)?["tag_name"].as_str()?.to_owned();
            wanted(&tag, current, nightly).then_some(tag)
        }

        #[test]
        fn copies_from_before_go_on_to_the_new_names() {
            let one = feed(&[release("v0.4.1-nightly.20261127", true)]);
            // On an old-named nightly, or on 0.4.0 with the nightly channel picked.
            assert_eq!(update(&one, "0.4.0-nightly.20261126", true).as_deref(), Some("v0.4.1-nightly.20261127"));
            assert_eq!(update(&one, "0.4.0-nightly.20261125", true).as_deref(), Some("v0.4.1-nightly.20261127"));
            assert_eq!(update(&one, "0.4.0", true).as_deref(), Some("v0.4.1-nightly.20261127"));
            // Stable: still nothing but 0.4.0, and an old-named nightly switched to stable gets it.
            assert_eq!(update(&one, "0.4.0", false), None);
            assert_eq!(update(&one, "0.4.0-nightly.20261126", false).as_deref(), Some("v0.4.0"));
            // From 2.0.2 and 2.0.3, as before.
            assert_eq!(update(&one, "2.0.2", true).as_deref(), Some("v0.4.1-nightly.20261127"));
            assert_eq!(update(&one, "2.0.3", false).as_deref(), Some("v0.4.0"));
            // One left behind until after 0.4.1 is out picks one of its nightlies over it (the
            // old order has nightlies after their version): a step on the way, as that
            // nightly has the new order and goes on to 0.4.1.
            let released = feed(&[release("v0.4.1", false), release("v0.4.1-nightly.20261128", true)]);
            assert_eq!(update(&released, "0.4.0-nightly.20261126", true).as_deref(), Some("v0.4.1-nightly.20261128"));
            assert_eq!(super::update(&released, "0.4.1-nightly.20261128", true).as_deref(), Some("v0.4.1"));
            // Once those are gone from the feed, straight on to the next ones.
            let later = feed(&[release("v0.4.2-nightly.20261210", true), release("v0.4.1", false)]);
            assert_eq!(update(&later, "0.4.0-nightly.20261126", true).as_deref(), Some("v0.4.2-nightly.20261210"));
        }
    }
}
