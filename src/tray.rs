//! The UI thread owns the Win32 message window. Tray callbacks queue commands and wake the UI.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once};

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// A left click on the icon: brings the window back, or plays/pauses if the setting says
    /// so. A double-click is two of these (on Windows, its own event between them is ignored).
    Click,
    /// The menu's "Show"/"Hide" item: whichever it says.
    Toggle,
    PlayPause,
    Next,
    Prev,
    Recognize,
    Settings,
    Quit,
}

static PENDING: Mutex<Vec<Cmd>> = Mutex::new(Vec::new());
static INTERACTING: AtomicBool = AtomicBool::new(false);

pub fn double_click_time() -> std::time::Duration {
    #[cfg(windows)]
    // SAFETY: no arguments; it only reads a setting.
    return std::time::Duration::from_millis(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() }.into());
}

pub struct Tray {
    icon: Icon,
    /// What the "Show"/"Hide" item says now: true for "Hide".
    shown: bool,
    /// The song the menu and tooltip show now, and whether it says "Pause".
    now: Now,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Now {
    /// "Title — Artist", or None when nothing's playing.
    song: Option<String>,
    playing: bool,
}

/// The icon and the menu items that change.
struct Icon {
    icon: TrayIcon,
    controls: MenuControls,
}

struct MenuControls {
    song: MenuItem,
    play: MenuItem,
    next: MenuItem,
    prev: MenuItem,
    toggle: MenuItem,
}

impl Tray {
    /// `wake` is called (from the UI thread's message loop) after each click.
    pub fn new(icon: &crate::appicon::Variant, wake: impl Fn() + Send + Sync + Clone + 'static) -> anyhow::Result<Self> {
        // The handlers are process-wide and can only be set once.
        static HANDLERS: Once = Once::new();
        HANDLERS.call_once(|| {
            let w = wake.clone();
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                match e {
                    TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => {
                        push(Cmd::Click, &w);
                    }
                    TrayIconEvent::Click { .. } | TrayIconEvent::DoubleClick { .. } => interact(&w),
                    _ => {}
                }
            }));
            MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
                if let Some(cmd) = menu_command(e.id.as_ref()) {
                    push(cmd, &wake);
                }
            }));
        });

        let png = icon.rgba(32).ok_or_else(|| anyhow::anyhow!("icon doesn't decode"))?;
        Ok(Self { icon: build(png)?, shown: false, now: Now::default() })
    }

    /// Show the action that reverses the current window visibility.
    pub fn set_shown(&mut self, shown: bool) {
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        self.icon.set_shown(shown);
    }

    /// The song (title and artists) in the menu and the tooltip, and "Pause" while it plays.
    pub fn set_now(&mut self, song: Option<(&str, &str)>, playing: bool) {
        // Skip per-frame allocation for unchanged metadata. A pause only
        // changes the state of the play/pause command.
        if !self.now.update(song, playing) {
            return;
        }
        self.icon.set_now(&self.now);
    }
}

impl Now {
    fn update(&mut self, song: Option<(&str, &str)>, playing: bool) -> bool {
        let same = match (self.song.as_deref(), song) {
            (Some(previous), Some((title, ""))) => previous == title,
            (Some(previous), Some((title, artist))) => {
                previous.strip_prefix(title).and_then(|s| s.strip_prefix(" — ")) == Some(artist)
            }
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.song = song.map(|(title, artist)| {
                if artist.is_empty() { title.to_owned() } else { format!("{title} — {artist}") }
            });
        }
        let changed = !same || self.playing != playing;
        self.playing = playing;
        changed
    }
}

fn menu_command(id: &str) -> Option<Cmd> {
    Some(match id {
        "play" => Cmd::PlayPause,
        "next" => Cmd::Next,
        "prev" => Cmd::Prev,
        "recognize" => Cmd::Recognize,
        "toggle" => Cmd::Toggle,
        "settings" => Cmd::Settings,
        "quit" => Cmd::Quit,
        _ => return None,
    })
}

impl Icon {
    fn set_shown(&self, shown: bool) {
        self.controls.set_shown(shown);
    }

    fn set_now(&self, now: &Now) {
        self.controls.set_now(now);
        let _ = self.icon.set_tooltip(Some(tooltip(now.song.as_deref())));
    }
}

impl MenuControls {
    fn set_shown(&self, shown: bool) {
        self.toggle.set_text(if shown { crate::tr!("window-tray-hide") } else { crate::tr!("window-tray-show") });
    }

    fn set_now(&self, now: &Now) {
        self.song.set_text(now.song.as_deref().map_or_else(|| crate::tr!("player-nothing-playing").to_owned(), menu_song));
        self.play.set_text(if now.playing { crate::tr!("ui-pause") } else { crate::tr!("ui-play") });
        for item in [&self.play, &self.next, &self.prev] {
            item.set_enabled(now.song.is_some());
        }
    }
}

/// The app name, with the song under it. Windows cuts a tooltip off at 127 characters
/// (UTF-16 ones), so a long one ends in "…" there instead.
fn tooltip(song: Option<&str>) -> String {
    let app = crate::tr!("window-app-name");
    let Some(song) = song else { return app.to_owned() };
    cut(&format!("{app}\n{song}"), 127, |g| g.encode_utf16().count())
}

/// The song line at the top of the menu. The menu is as wide as its widest item, so a
/// long title would stretch it across the screen; past 60 letters it ends in "…".
fn menu_song(song: &str) -> String {
    cut(song, 60, |_| 1)
}

/// `s`, or as much of it as fits in `max` with a "…" after, where `len` measures each
/// letter. It's cut between letters as a reader sees them (an accent or an emoji made
/// of several characters stays whole).
fn cut(s: &str, max: usize, len: impl Fn(&str) -> usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if s.graphemes(true).map(&len).sum::<usize>() <= max {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut used = len("…");
    for g in s.graphemes(true) {
        used += len(g);
        if used > max {
            break;
        }
        out.push_str(g);
    }
    // No space before the "…".
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

fn build_menu() -> anyhow::Result<(Menu, MenuControls)> {
    let song = MenuItem::with_id("song", crate::tr!("player-nothing-playing"), false, None);
    let play = MenuItem::with_id("play", crate::tr!("ui-play"), false, None);
    let next = MenuItem::with_id("next", crate::tr!("ui-next"), false, None);
    let prev = MenuItem::with_id("prev", crate::tr!("ui-previous"), false, None);
    let toggle = MenuItem::with_id("toggle", crate::tr!("window-tray-show"), true, None);
    let menu = Menu::with_items(&[
        &song,
        &play,
        &next,
        &prev,
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("recognize", crate::tr!("recognize-song"), true, None),
        &MenuItem::with_id("settings", crate::tr!("settings-title"), true, None),
        &toggle,
        &MenuItem::with_id("quit", crate::tr!("window-quit"), true, None),
    ])?;
    Ok((menu, MenuControls { song, play, next, prev, toggle }))
}

fn build(png: image::RgbaImage) -> anyhow::Result<Icon> {
    let (menu, controls) = build_menu()?;
    let (w, h) = png.dimensions();
    #[allow(unused_mut)]
    let mut builder = TrayIconBuilder::new()
        .with_icon(tray_icon::Icon::from_rgba(png.into_raw(), w, h)?)
        .with_tooltip(crate::tr!("window-app-name"))
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false);
    let icon = builder.build()?;
    Ok(Icon { icon, controls })
}

fn push(cmd: Cmd, wake: &impl Fn()) {
    INTERACTING.store(true, Ordering::Relaxed);
    PENDING.lock().unwrap().push(cmd);
    wake();
}

fn interact(wake: &impl Fn()) {
    INTERACTING.store(true, Ordering::Relaxed);
    wake();
}

/// Clicks since the last call.
pub fn take() -> Vec<Cmd> {
    std::mem::take(&mut *PENDING.lock().unwrap())
}

/// The UI may be losing focus because a tray icon or menu is being used.
pub fn interacting() -> bool {
    INTERACTING.load(Ordering::Relaxed)
}

/// The frame that saw the tray interaction has now handled focus and tray commands.
pub fn finish_interaction() {
    INTERACTING.store(false, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    // Construct the same native menu used by the tray, without registering
    // an icon on the real taskbar or sending any desktop input.
    #[cfg(windows)]
    #[test]
    fn native_menu_routes_commands_and_tracks_the_current_player() {
        let (menu, controls) = build_menu().unwrap();
        let actions: Vec<_> = menu.items().iter().filter_map(|entry| menu_command(entry.id().as_ref())).collect();
        assert_eq!(actions, [Cmd::PlayPause, Cmd::Next, Cmd::Prev, Cmd::Recognize, Cmd::Settings, Cmd::Toggle, Cmd::Quit]);
        assert_eq!(menu_command("song"), None);
        assert_eq!(menu_command("unrelated"), None);
        assert!(!controls.play.is_enabled());
        controls.set_shown(true);
        assert_eq!(controls.toggle.text(), "Hide Youtify");
        controls.set_shown(false);
        assert_eq!(controls.toggle.text(), "Show Youtify");

        let mut now = Now::default();
        assert!(now.update(Some(("Song", "Artist")), true));
        controls.set_now(&now);
        assert_eq!(controls.song.text(), "Song — Artist");
        assert_eq!(controls.play.text(), "Pause");
        assert!(controls.play.is_enabled() && controls.next.is_enabled() && controls.prev.is_enabled());
        assert!(!now.update(Some(("Song", "Artist")), true));
        assert!(now.update(Some(("Spotify", "")), false));
        controls.set_now(&now);
        assert_eq!(controls.play.text(), "Play");
        assert_eq!(controls.song.text(), "Spotify");
        assert!(now.update(None, false));
        controls.set_now(&now);
        assert!(!controls.play.is_enabled() && !controls.next.is_enabled() && !controls.prev.is_enabled());
    }

    #[test]
    fn tooltip_fits_windows() {
        assert_eq!(tooltip(None), "Youtify");
        assert_eq!(tooltip(Some("Song — Artist")), "Youtify\nSong — Artist");
        // Just fits: left as it is.
        let fits = "a".repeat(127 - 8);
        assert_eq!(tooltip(Some(&fits)), format!("Youtify\n{fits}"));
        assert_eq!(tooltip(Some(&"a".repeat(200))), format!("Youtify\n{}…", "a".repeat(118)));
        // Cut between characters, never inside one (an emoji is two UTF-16 ones).
        let emoji = tooltip(Some(&"😀".repeat(100)));
        assert_eq!(emoji, format!("Youtify\n{}…", "😀".repeat(59)));
        assert!(emoji.encode_utf16().count() <= 127);
    }

    #[test]
    fn menu_song_stays_narrow() {
        assert_eq!(menu_song("Song — Artist"), "Song — Artist");
        let fits = "a".repeat(60);
        assert_eq!(menu_song(&fits), fits);
        assert_eq!(menu_song(&"a".repeat(200)), format!("{}…", "a".repeat(59)));
        // An emoji made of several characters, and a letter with its accent apart, stay whole.
        let family = "👨‍👩‍👧";
        assert_eq!(menu_song(&family.repeat(100)), format!("{}…", family.repeat(59)));
        let e = "e\u{301}";
        assert_eq!(menu_song(&e.repeat(100)), format!("{}…", e.repeat(59)));
        // No space left hanging before the "…".
        assert_eq!(menu_song(&format!("{} b{}", "a".repeat(58), "c".repeat(50))), format!("{}…", "a".repeat(58)));
    }
}
