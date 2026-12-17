//! Register Youtify for the current Windows user under the Run registry key.

use std::path::{Path, PathBuf};

/// What the system starts the app with, so it knows the user didn't.
pub const FLAG: &str = "--autostart";

/// How the app opens when the system starts it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Off,
    Window,
    Minimized,
    Tray,
}

impl Start {
    pub const ALL: [Self; 4] = [Self::Off, Self::Window, Self::Minimized, Self::Tray];

    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Window => "window",
            Self::Minimized => "minimized",
            Self::Tray => "tray",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL.into_iter().find(|s| s.key() == key).unwrap_or_default()
    }
}

/// Whether the system started this launch (see [`FLAG`]).
pub fn launched() -> bool {
    std::env::args_os().skip(1).any(|a| a == FLAG)
}

/// Whether the app can put itself in the system's list here.
pub fn supported() -> bool {
    true
}

/// Have the system start this copy when the user signs in, or no longer. Copies share
/// the one entry, so the last one that set it is the one that starts.
pub fn set(on: bool) -> anyhow::Result<()> {
    let exe = exe()?;
    log::info!("open when signing in: {}", if on { "on" } else { "off" });
    imp::set(on, &exe)
}

fn exe() -> anyhow::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if exe.to_string_lossy().contains(['\n', '\r']) {
        anyhow::bail!("its path has a line break in it");
    }
    Ok(exe)
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
    use windows::core::{HSTRING, PCWSTR};

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "ytm-rs";

    pub fn set(on: bool, exe: &Path) -> anyhow::Result<()> {
        let (key, name) = (HSTRING::from(KEY), HSTRING::from(NAME));
        if !on {
            let res = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) };
            // Already gone is what was asked for.
            if res.is_err() && res != ERROR_FILE_NOT_FOUND {
                res.ok()?;
            }
            return Ok(());
        }
        let data: Vec<u16> = super::command_line(exe).encode_wide().chain(Some(0)).collect();
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, PCWSTR(name.as_ptr()), REG_SZ.0, Some(data.as_ptr().cast()), (data.len() * 2) as u32) }.ok()?;
        Ok(())
    }
}

/// Windows' command line: the path quoted, as it may have spaces.
fn command_line(exe: &Path) -> std::ffi::OsString {
    let mut line = std::ffi::OsString::from("\"");
    line.push(exe);
    line.push(format!("\" {FLAG}"));
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        for s in Start::ALL {
            assert_eq!(Start::from_key(s.key()), s);
        }
        assert_eq!(Start::from_key(""), Start::Off);
        assert_eq!(Start::from_key("later"), Start::Off);
    }

    #[test]
    fn the_command_line_quotes_the_path() {
        assert_eq!(command_line(Path::new(r"C:\Program Files\ytm-rs\ytm-rs.exe")), r#""C:\Program Files\ytm-rs\ytm-rs.exe" --autostart"#);
    }

}
