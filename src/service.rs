//! Which of the three services the window is showing: the floating switch's
//! left-to-right order is YouTube, YouTube Music (the main, default window),
//! Spotify. Each service keeps its own profile (theme, volume, quality,
//! downloads, …) under keys prefixed with [`Service::key`]; nothing personal
//! is shared between them. Whole-app settings (proxy, updates, window, …)
//! stay unprefixed and belong to no service — see `ui::pages` settings tabs.

use egui::Color32;

/// One switchable service. The Google two share a sign-in session; Spotify
/// is a fully separate engine, profile and data directory.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Service {
    YouTube,
    #[default]
    YouTubeMusic,
    Spotify,
}

impl Service {
    /// Left to right, as the switch draws them: YouTube, YouTube Music, Spotify.
    pub const ALL: [Self; 3] = [Self::YouTube, Self::YouTubeMusic, Self::Spotify];

    /// Position in [`Self::ALL`], for indexing per-service profile arrays.
    pub fn index(self) -> usize {
        match self {
            Self::YouTube => 0,
            Self::YouTubeMusic => 1,
            Self::Spotify => 2,
        }
    }

    /// Storage-key prefix for this service's personal settings (`yt_…` etc.).
    pub fn key(self) -> &'static str {
        match self {
            Self::YouTube => "yt",
            Self::YouTubeMusic => "ytm",
            Self::Spotify => "sp",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "yt" => Self::YouTube,
            "sp" => Self::Spotify,
            // The main window, and anything unrecognised/saved by older builds.
            _ => Self::YouTubeMusic,
        }
    }

    /// Proper-noun labels; deliberately not localised (they are product names).
    pub fn label(self) -> &'static str {
        match self {
            Self::YouTube => "YouTube",
            Self::YouTubeMusic => "YouTube Music",
            Self::Spotify => "Spotify",
        }
    }

    /// The accent the switch pill and window chrome use while this service
    /// is active. YouTube Music's entry is only the pill's; the page accent
    /// still comes from the per-service theme.
    pub fn accent(self) -> Color32 {
        match self {
            Self::YouTube => Color32::from_rgb(0xff, 0x00, 0x33),
            Self::YouTubeMusic => Color32::from_rgb(0xff, 0x4d, 0x45),
            Self::Spotify => Color32::from_rgb(0x1d, 0xb9, 0x54),
        }
    }

    /// The theme preset this service opens with before the listener has
    /// picked one here: its own base look (flat red for YouTube, flat
    /// green for Spotify, the app's animated look for YouTube Music).
    pub fn opening_preset_id(self) -> &'static str {
        match self {
            Service::YouTube => "youtube",
            Service::Spotify => "spotify",
            Service::YouTubeMusic => crate::preset::DEFAULT_ID,
        }
    }

    /// The storage key under which this profile's `field` is saved.
    pub fn storage_key(self, field: &str) -> String {
        format!("{}_{field}", self.key())
    }
}

/// One service's personal preferences, each under its service-prefixed
/// keys. Absent values mean "not set for this service yet": the service's
/// own defaults apply at switch time (see `ui`'s profile sync).
#[derive(Clone, Default)]
pub struct ServiceProfile {
    pub volume: Option<f32>,
    /// The theme preset id this service last showed.
    pub theme: Option<String>,
    /// The accent source key (`AccentSource::key` in `ui`) this service
    /// last showed: "", "system", "file" or "#rrggbb".
    pub accent_key: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_is_youtube_music_spotify_with_music_in_the_middle() {
        assert_eq!(Service::ALL, [Service::YouTube, Service::YouTubeMusic, Service::Spotify]);
        assert_eq!(Service::default(), Service::YouTubeMusic);
        assert_eq!(Service::YouTubeMusic.index(), 1);
    }

    #[test]
    fn keys_round_trip_and_unknown_means_music() {
        for s in Service::ALL {
            assert_eq!(Service::from_key(s.key()), s);
        }
        assert_eq!(Service::from_key(""), Service::YouTubeMusic);
        assert_eq!(Service::from_key("nonsense"), Service::YouTubeMusic);
        assert_eq!(Service::Spotify.storage_key("volume"), "sp_volume");
        assert_eq!(Service::YouTube.storage_key("theme"), "yt_theme");
    }
}
