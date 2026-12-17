use url::Url;

pub const PLAYER: &str = "https://open.spotify.com/";

pub fn allowed(input: String) -> bool {
    let Ok(url) = Url::parse(&input) else {
        return false;
    };
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some("open.spotify.com" | "accounts.spotify.com" | "www.spotify.com")
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotify_https_only() {
        for url in [
            PLAYER,
            "https://open.spotify.com/search/artist",
            "https://accounts.spotify.com/login",
        ] {
            assert!(allowed(url.into()));
        }
        for url in [
            "http://open.spotify.com/",
            "https://open.spotify.com.evil.invalid",
            "https://example.org@open.spotify.com",
            "https://open.spotify.com:8443",
            "file:///hello",
            "spotify:album:x",
        ] {
            assert!(!allowed(url.into()));
        }
    }
}
