//! Direct InnerTube `/player` call using the visionOS client.
//!
//! As of Oct 2026 this client returns plain (unciphered) stream URLs that need neither
//! signature deobfuscation nor a PO token, and googlevideo serves every byte range for
//! them; the web clients' streams need a PO token or get cut off after 1 MiB, so this
//! is the path for everyone except signed-in Premium accounts (see `webmusic.rs`).
//! Some networks get a YouTube experiment that cuts this client's file URLs off at
//! 1 MiB too (Nov 2026); its HLS segments still play there (`hls_audio`, `hls.rs`).
//! Mirrors yt-dlp's `visionos` client definition; update together if YouTube changes it.

use serde_json::{Value, json};

use crate::locale::ENGLISH;

pub const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
pub const IOS_PRODUCER_UA: &str = "com.google.ios.youtubeproducer/0.147.945 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";

/// The audio format a stream is picked in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Want {
    /// To play: whichever sounds best, Opus or AAC.
    Play,
    /// A download saved as .m4a: AAC only.
    Aac,
    /// A download saved as .opus: Opus first, AAC where the song has none.
    Opus,
}

pub struct Stream {
    pub url: String,
    pub size: u64,
    pub duration_ms: u64,
    /// dB above YouTube's -14 LUFS loudness target (positive = louder).
    pub loudness_db: Option<f32>,
    /// Opus in WebM; otherwise AAC in MP4.
    pub opus: bool,
}

/// A format's loudness relative to YouTube's target, falling back to the track-level
/// figure in `playerConfig.audioConfig`.
pub fn loudness(resp: &Value, format: &Value) -> Option<f32> {
    format["loudnessDb"].as_f64().map(|v| v as f32).or_else(|| {
        let a = &resp["playerConfig"]["audioConfig"];
        let track = a["trackAbsoluteLoudnessLkfs"].as_f64().or_else(|| a["perceptualLoudnessDb"].as_f64())?;
        Some((track - a["loudnessTargetLkfs"].as_f64().unwrap_or(-14.0)) as f32)
    })
}

/// The audio format with `itag`, in the video's own language. A video with dubbed audio
/// lists each itag once for every language, the dubs first (Arabic leads, alphabetically).
/// The original track says so in its `xtags`; failing that, the default one.
pub fn audio_format(formats: &[Value], itag: u64) -> Option<&Value> {
    let same = || formats.iter().filter(move |f| f["itag"] == itag);
    same().find(|f| f["xtags"].as_str().is_some_and(is_original)).or_else(|| same().find(|f| f["audioTrack"]["audioIsDefault"] == true)).or_else(|| same().next())
}

/// `xtags` (URL-safe base64 of a protobuf of key/value pairs) holds `acont=original` for a
/// video's original audio track, where a dub has `acont=dubbed` or `acont=dubbed-auto`.
fn is_original(xtags: &str) -> bool {
    use base64::Engine;
    // The pair's key and value, each after its field tag and length.
    const PAIR: &[u8] = b"\x05acont\x12\x08original";
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(xtags.trim_end_matches('=')).is_ok_and(|b| b.windows(PAIR.len()).any(|w| w == PAIR))
}

/// The Android VR client's queue for an album's playlist (`OLAK5uy_…`). Unlike the web
/// clients, which list a track's music video when it has one, it lists the album's songs.
/// Needs no sign-in or PO token. Mirrors Morphe's "Play albums songs" patch
/// (github.com/MorpheApp/morphe-patches, `PlaylistRequest.java`); update together.
pub async fn album_queue(http: &reqwest::Client, playlist_id: &str) -> anyhow::Result<Value> {
    const VERSION: &str = "1.73.21";
    let body = json!({
        "context": {"client": {
            "clientName": "ANDROID_VR",
            "clientVersion": VERSION,
            "deviceMake": "Pico",
            "deviceModel": "A8110",
            "osName": "Android",
            "osVersion": "10",
            "androidSdkVersion": 29,
            // English whatever Settings › Song info says, so the playlist's title says
            // "Album - …" (`album_songs` reads it).
            "hl": ENGLISH.hl,
            "gl": ENGLISH.gl,
        }},
        "playlistId": playlist_id,
        "contentCheckOk": true,
        "racyCheckOk": true,
    });
    Ok(http
        .post("https://youtubei.googleapis.com/youtubei/v1/next?prettyPrint=false")
        .header("User-Agent", format!("com.google.android.apps.youtube.vr.pico/{VERSION} (Linux; U; Android 10; A8110 Build/QKQ1) gzip"))
        .header("X-YouTube-Client-Name", "28")
        .header("X-YouTube-Client-Version", VERSION)
        .timeout(std::time::Duration::from_secs(8))
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// Opus (itag 251, about 130-160 kbps) when the song has it and `want` takes it, else AAC.
pub async fn audio_stream(http: &reqwest::Client, video_id: &str, visitor_data: &str, want: Want) -> anyhow::Result<Stream> {
    let resp = player_with(http, video_id, visitor_data, &VISIONOS).await?;
    pick_audio(&resp, video_id, want, "visionOS")
}

/// [`audio_stream`] as iOS Producer, for a Made for Kids song (see [`IOS_PRODUCER`]).
pub async fn ios_producer_audio_stream(http: &reqwest::Client, video_id: &str, visitor_data: &str) -> anyhow::Result<Stream> {
    let resp = player_with(http, video_id, visitor_data, &IOS_PRODUCER).await?;
    pick_audio(&resp, video_id, Want::Aac, "iOS Producer")
}

fn pick_audio(resp: &Value, video_id: &str, want: Want, client_label: &str) -> anyhow::Result<Stream> {
    // Opus in WebM (251) when it's wanted; AAC-LC in MP4 (140), HE-AAC (139) as fallbacks.
    let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
    let itags: &[u64] = if want == Want::Aac { &[140, 139] } else { &[251, 140, 139] };
    itags
        .iter()
        .find_map(|itag| {
            let f = audio_format(formats, *itag)?;
            log::info!("{client_label}: {video_id} itag {itag} ({} kbps)", f["averageBitrate"].as_u64().or(f["bitrate"].as_u64()).unwrap_or(0) / 1000);
            Some(Stream {
                url: f["url"].as_str()?.to_owned(),
                size: f["contentLength"].as_str()?.parse().ok()?,
                duration_ms: f["approxDurationMs"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0),
                loudness_db: loudness(resp, f),
                opus: *itag == 251,
            })
        })
        .ok_or_else(|| anyhow::anyhow!("no audio stream in {client_label} player response"))
}

/// The AAC stream as HLS segments: what plays where YouTube cuts the visionOS player's
/// progressive URLs off at 1 MiB without a PO token (see `hls.rs`).
pub struct HlsStream {
    /// Each segment's start (s) and URL.
    pub segments: Vec<(f64, String)>,
    pub duration_ms: u64,
    pub loudness_db: Option<f32>,
}

/// HLS audio: itag 234, the AAC-LC of itag 140. (233, HE-AAC, needs SBR, which
/// Symphonia's decoder doesn't do.)
pub async fn hls_audio(http: &reqwest::Client, video_id: &str, visitor_data: &str) -> anyhow::Result<HlsStream> {
    let resp = player(http, video_id, visitor_data).await?;
    let master_url = resp["streamingData"]["hlsManifestUrl"].as_str().ok_or_else(|| anyhow::anyhow!("no HLS manifest in visionOS player response"))?;
    let get = |url: String| async move {
        let r = http.get(url).header("User-Agent", UA).timeout(std::time::Duration::from_secs(8)).send().await?.error_for_status()?;
        anyhow::Ok(r.text().await?)
    };
    let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
    let aac = audio_format(formats, 140);
    let track = aac.and_then(|f| f["audioTrack"]["id"].as_str());
    let master = get(master_url.to_owned()).await?;
    let media_url = hls_audio_playlist(&master, "234", track).ok_or_else(|| anyhow::anyhow!("no AAC audio (234) in the HLS manifest"))?;
    let (segments, listed) = hls_segments(&get(media_url).await?);
    anyhow::ensure!(!segments.is_empty(), "empty HLS audio playlist");
    let duration_ms = aac.and_then(|f| f["approxDurationMs"].as_str()?.parse().ok()).unwrap_or((listed * 1000.0) as u64);
    log::info!("visionOS: {video_id} HLS itag 234 ({} segments)", segments.len());
    Ok(HlsStream { segments, duration_ms, loudness_db: loudness(&resp, aac.unwrap_or(&Value::Null)) })
}

/// The URI of an HLS master playlist's audio rendition in `group`: the one of `track`
/// (an `audioTrack` id, see [`audio_format`]) when the video has dubs, which the group
/// lists too, and none of them marked default.
fn hls_audio_playlist(master: &str, group: &str, track: Option<&str>) -> Option<String> {
    let group = format!("GROUP-ID=\"{group}\"");
    // A rendition without a URI plays from the video variants: of no use here.
    let renditions = || master.lines().filter(|l| l.starts_with("#EXT-X-MEDIA:") && l.contains("TYPE=AUDIO") && l.contains(&group) && l.contains("URI=\""));
    let wanted = track.map(|t| format!("YT-EXT-AUDIO-CONTENT-ID=\"{t}\""));
    let l = wanted.and_then(|w| renditions().find(|l| l.contains(&w))).or_else(|| renditions().next())?;
    let uri = &l[l.find("URI=\"")? + 5..];
    Some(uri[..uri.find('"')?].to_owned())
}

/// A media playlist's segments, each one's start (s, the `#EXTINF` durations before it)
/// and URL, and their length in all.
fn hls_segments(media: &str) -> (Vec<(f64, String)>, f64) {
    let (mut out, mut at, mut dur) = (Vec::new(), 0.0, 0.0);
    for line in media.lines().map(str::trim) {
        if let Some(d) = line.strip_prefix("#EXTINF:") {
            dur = d.split(',').next().and_then(|d| d.trim().parse().ok()).unwrap_or(0.0);
        } else if !line.is_empty() && !line.starts_with('#') {
            out.push((at, line.to_owned()));
            at += dur;
            dur = 0.0;
        }
    }
    (out, at)
}

/// A video's H.264 in fragmented MP4, the only video this app decodes.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoStream {
    pub url: String,
    pub width: u32,
    pub height: u32,
    /// The format's mime type (`video/mp4; codecs=...`): a download's
    /// container follows it.
    pub mime: String,
    /// Last byte of the header.
    pub init_end: u64,
    /// First and last byte of the fragment index.
    pub index: (u64, u64),
}

/// The best of `formats` at most `max_height` tall. Of two as tall, the lower frame rate:
/// a 60 fps video takes twice the decoding, which 720p already can't keep up with.
fn pick_video(formats: &[Value], max_height: u64) -> Option<VideoStream> {
    let range = |v: &Value| Some((v["start"].as_str()?.parse().ok()?, v["end"].as_str()?.parse().ok()?));
    formats
        .iter()
        .filter(|f| f["mimeType"].as_str().is_some_and(|m| m.starts_with("video/mp4") && m.contains("avc1")))
        .filter(|f| f["height"].as_u64().is_some_and(|h| h <= max_height))
        .max_by_key(|f| (f["height"].as_u64(), std::cmp::Reverse(f["fps"].as_u64())))
        .and_then(|f| {
            let (_, init_end) = range(&f["initRange"])?;
            Some(VideoStream { url: f["url"].as_str()?.to_owned(), width: f["width"].as_u64()? as u32, height: f["height"].as_u64()? as u32, mime: f["mimeType"].as_str().unwrap_or("video/mp4").to_owned(), init_end, index: range(&f["indexRange"])? })
        })
}

pub async fn video_stream(http: &reqwest::Client, video_id: &str, visitor_data: &str, max_height: u64) -> anyhow::Result<VideoStream> {
    let resp = player(http, video_id, visitor_data).await?;
    let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
    pick_video(formats, max_height).ok_or_else(|| anyhow::anyhow!("no H.264 video in visionOS player response"))
}

/// Resolve both tracks from one player response. The audio and video must
/// describe the same playback, and neither should wait for a second request.
fn video_audio_tags(quality:u8,aac:bool)->&'static [u64]{
    match (quality,aac) {
        (1,true)=> &[140,141,251,139,250,249],
        (1,false)=> &[140,251,141,250,139,249],
        (2,true)=> &[139,140,249,250,251,141],
        (2,false)=> &[249,139,250,140,251,141],
        (_,true)=> &[141,140,251,250,139,249],
        _=> &[141,251,140,250,249,139],
    }
}

/// One video's playable tracks, kept in memory only while it is open.
/// A quality change can reuse them briefly without a second player lookup.
pub struct HdFormats {
    fetched: std::time::Instant,
    pub videos: Vec<VideoStream>,
    #[cfg(any(feature = "mpv-hw", test))]
    pub segmented: bool,
    audio: Vec<(u64, Stream)>,
}

impl HdFormats {
    fn parse(resp: &Value) -> Self {
        let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
        let mut videos: Vec<_> = [2160, 1440, 1080, 720, 480, 360]
            .into_iter().filter_map(|limit| pick_hd_limit(formats, limit)).collect();
        videos.dedup_by_key(|v| v.width.min(v.height));
        let audio = video_audio_tags(0, false).iter().filter_map(|&tag| {
            let f = audio_format(formats, tag)?;
            let size = f["contentLength"].as_str()?.parse().ok()?;
            let duration_ms = f["approxDurationMs"].as_str().and_then(|d| d.parse().ok())
                .filter(|ms| *ms > 0)
                .or_else(|| resp["videoDetails"]["lengthSeconds"].as_str()?.parse::<u64>().ok()?.checked_mul(1000))
                .unwrap_or(0);
            Some((tag, Stream {
                url: f["url"].as_str()?.to_owned(), size, duration_ms,
                loudness_db: loudness(resp, f), opus: matches!(tag, 249..=251),
            }))
        }).collect();
        Self {
            fetched: std::time::Instant::now(), videos, audio,
            #[cfg(any(feature = "mpv-hw", test))]
            segmented: false,
        }
    }

    pub fn fresh(&self) -> bool {
        self.fetched.elapsed().as_secs() < 120
    }

    pub fn select(&self, limit: u32, aac: bool, quality: u8) -> Option<(&VideoStream, &Stream)> {
        let video = self.videos.iter().find(|v| v.width.min(v.height) <= limit)?;
        let (tag, audio) = video_audio_tags(quality, aac).iter()
            .find_map(|tag| self.audio.iter().find(|(t, _)| t == tag))?;
        let rate = audio.size.saturating_mul(8).checked_div(audio.duration_ms).unwrap_or(0);
        log::info!("YouTube audio itag {tag}, {rate} kbps");
        Some((video, audio))
    }
}

// Keep the two playlists from the same manifest. Only use paired HTTPS
// renditions, never pass arbitrary local paths or protocols to the player.
fn hls_formats(resp: &Value, master: &str) -> anyhow::Result<HdFormats> {
    let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
    let aac = audio_format(formats, 140);
    let track = aac.and_then(|f| f["audioTrack"]["id"].as_str());
    let url = hls_audio_playlist(master, "234", track)
        .filter(|url| url.starts_with("https://"))
        .ok_or_else(|| anyhow::anyhow!("no HLS AAC rendition"))?;
    let duration_ms = aac.and_then(|f| f["approxDurationMs"].as_str()?.parse().ok())
        .or_else(|| resp["videoDetails"]["lengthSeconds"].as_str()?.parse::<u64>().ok()?.checked_mul(1000))
        .unwrap_or(0);
    let audio = Stream { url, duration_ms, size: 0, loudness_db: None, opus: false };
    let mut videos = Vec::new();
    let mut lines = master.lines().map(str::trim);
    while let Some(line) = lines.next() {
        let Some(info) = line.strip_prefix("#EXT-X-STREAM-INF:") else { continue };
        if !info.contains("AUDIO=\"234\"") { continue; }
        let Some((width, height)) = info.split(',').find_map(|field| {
            let (w, h) = field.trim().strip_prefix("RESOLUTION=")?.split_once('x')?;
            Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
        }) else { continue };
        if width == 0 || height == 0 { continue; }
        let Some(url) = lines.next().filter(|s| s.starts_with("https://")) else { continue };
        videos.push(VideoStream {
            width, height, url: url.to_owned(), mime: "application/vnd.apple.mpegurl".to_owned(),
            // Only the CPU file reader uses byte ranges. HLS is mpv-only.
            index: (0, 0), init_end: 0,
        });
    }
    anyhow::ensure!(!videos.is_empty(), "no paired HLS video rendition");
    videos.sort_by_key(|v| std::cmp::Reverse(v.width.min(v.height)));
    videos.dedup_by_key(|v| v.width.min(v.height));
    Ok(HdFormats {
        fetched: std::time::Instant::now(), videos, audio: vec![(140, audio)],
        #[cfg(any(feature = "mpv-hw", test))]
        segmented: true,
    })
}

pub async fn hd_streams(http: &reqwest::Client, video_id: &str, visitor_data: &str, segmented: bool) -> anyhow::Result<HdFormats> {
    let resp = player(http, video_id, visitor_data).await?;
    if !segmented {
        let formats = HdFormats::parse(&resp);
        if !formats.videos.is_empty() && !formats.audio.is_empty() {
            return Ok(formats);
        }
    }
    let url = resp["streamingData"]["hlsManifestUrl"].as_str().ok_or_else(|| anyhow::anyhow!("no HLS manifest"))?;
    let master = http.get(url).header("User-Agent", UA).timeout(std::time::Duration::from_secs(8))
        .send().await?.error_for_status()?.text().await?;
    hls_formats(&resp, &master)
}

/// The hardware tier's pick: the tallest video the client offers
/// (up to 2160p), plain URLs only. Height wins first: a 2160p VP9
/// beats a 1080p H.264 (libmpv hardware-decodes VP9/AV1 on modern
/// GPUs and falls back to software where not). At equal height and
/// frame rate the friendlier codec wins (AVC, then VP9, then AV1).
#[cfg(test)]
fn pick_hd_video(formats: &[Value]) -> Option<VideoStream> { pick_hd_limit(formats,2160) }

fn pick_hd_limit(formats: &[Value], limit:u32) -> Option<VideoStream> {
    let range = |v: &Value| -> Option<(u64,u64)> {Some((v["start"].as_str()?.parse().ok()?, v["end"].as_str()?.parse().ok()?))};
    let codec_rank = |f: &Value| {
        let mime = f["mimeType"].as_str().unwrap_or_default();
        if mime.contains("avc1") {
            3
        } else if mime.contains("vp09") || mime.contains("vp9") {
            2
        } else if mime.contains("av01") {
            1
        } else {
            0
        }
    };
    formats
        .iter()
        .filter(|f| f["mimeType"].as_str().is_some_and(|m| m.starts_with("video/")))
        .filter(|f| f["url"].as_str().is_some())
        .filter(|f| range(&f["initRange"]).is_some() && range(&f["indexRange"]).is_some())
        .filter(|f| f["height"].as_u64().zip(f["width"].as_u64()).is_some_and(|(h,w)|h.min(w)<=u64::from(limit)))
        .max_by_key(|f| (f["height"].as_u64().min(f["width"].as_u64()), f["fps"].as_u64(), codec_rank(f)))
        .and_then(|f| {
            let (_, init_end) = range(&f["initRange"])?;
            Some(VideoStream { url: f["url"].as_str()?.to_owned(), width: f["width"].as_u64()? as u32, height: f["height"].as_u64()? as u32, mime: f["mimeType"].as_str().unwrap_or("video/mp4").to_owned(), init_end, index: range(&f["indexRange"])? })
        })
}

/// A download's pick: the tallest format with a plain URL, avc1 first at
/// any height (mp4 in, mp4 out), then the tallest of any other codec.
/// Ciphered formats (no plain `url`) are never picked here: this client
/// profile's gifts are the unciphered ladder, up to 2160p.
pub fn pick_download_video(formats: &[Value]) -> Option<VideoStream> {
    let range = |v: &Value| Some((v["start"].as_str()?.parse().ok()?, v["end"].as_str()?.parse().ok()?));
    let to_stream = |f: &Value| {
        let (_, init_end) = range(&f["initRange"])?;
        Some(VideoStream {
            url: f["url"].as_str()?.to_owned(),
            width: f["width"].as_u64()? as u32,
            height: f["height"].as_u64()? as u32,
            mime: f["mimeType"].as_str().unwrap_or("video/mp4").to_owned(),
            init_end,
            index: range(&f["indexRange"])?,
        })
    };
    let downloadable = |f: &Value| {
        f["mimeType"].as_str().is_some_and(|m| m.starts_with("video/"))
            && f["url"].as_str().is_some()
            && f["height"].as_u64().is_some()
    };
    let key = |f: &Value| (f["height"].as_u64(), f["fps"].as_u64(), f["bitrate"].as_u64());
    formats
        .iter()
        .filter(|f| downloadable(f) && f["mimeType"].as_str().is_some_and(|m| m.starts_with("video/mp4") && m.contains("avc1")))
        .max_by_key(|f| key(f))
        .or_else(|| formats.iter().filter(|f| downloadable(f)).max_by_key(|f| key(f)))
        .and_then(to_stream)
}

/// The best downloadable picture stream for a video (see
/// [`pick_download_video`]): plain URLs, up to 2160p.
pub async fn download_video_stream(http: &reqwest::Client, video_id: &str, visitor_data: &str) -> anyhow::Result<VideoStream> {
    let resp = player(http, video_id, visitor_data).await?;
    let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
    pick_download_video(formats).ok_or_else(|| anyhow::anyhow!("no downloadable video in visionOS player response"))
}

/// A client the player is asked as, with the profile yt-dlp uses for it
/// (`yt_dlp/extractor/youtube/_base.py`).
struct Client {
    name: &'static str,
    /// `X-YouTube-Client-Name`.
    id: &'static str,
    version: &'static str,
    ua: &'static str,
    model: &'static str,
    os: &'static str,
    os_version: &'static str,
}

const VISIONOS: Client = Client { name: "VISIONOS", id: "101", version: "1.02", ua: UA, model: "RealityDevice17,1", os: "visionOS", os_version: "26.5.23O471" };

/// What plays Made for Kids songs, which visionOS says aren't available (#497): direct
/// AAC files, with no PO token or cipher.
const IOS_PRODUCER: Client = Client { name: "IOS_PRODUCER", id: "92", version: "0.147.945", ua: IOS_PRODUCER_UA, model: "iPhone16,2", os: "iPhone", os_version: "18.3.2.22D82" };

async fn player(http: &reqwest::Client, video_id: &str, visitor_data: &str) -> anyhow::Result<Value> {
    player_with(http, video_id, visitor_data, &VISIONOS).await
}

async fn player_with(http: &reqwest::Client, video_id: &str, visitor_data: &str, client: &Client) -> anyhow::Result<Value> {
    let body = json!({
        "context": {"client": {
            "clientName": client.name,
            "clientVersion": client.version,
            "deviceMake": "Apple",
            "deviceModel": client.model,
            "userAgent": client.ua,
            "osName": client.os,
            "osVersion": client.os_version,
            // English: why a song can't play is matched as English text (`ui::responses`).
            "hl": ENGLISH.hl,
            "gl": ENGLISH.gl,
            "visitorData": visitor_data,
        }},
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true,
    });
    let resp: Value = http
        .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("User-Agent", client.ua)
        .header("X-YouTube-Client-Name", client.id)
        .header("X-YouTube-Client-Version", client.version)
        .header("X-Goog-Visitor-Id", visitor_data)
        .header("Origin", "https://www.youtube.com")
        .timeout(std::time::Duration::from_secs(8))
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let status = &resp["playabilityStatus"];
    if status["status"] != "OK" {
        return Err(Refused {
            status: status["status"].as_str().unwrap_or("UNPLAYABLE").to_owned(),
            reason: status["reason"].as_str().unwrap_or("no reason given").to_owned(),
        }
        .into());
    }
    Ok(resp)
}

/// The player's `playabilityStatus` when it won't play the video: `status` is
/// LOGIN_REQUIRED, UNPLAYABLE, ERROR and so on, `reason` the words it gives.
#[derive(Debug)]
pub struct Refused {
    pub status: String,
    pub reason: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.status, self.reason)
    }
}

impl std::error::Error for Refused {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segmented_video_stays_paired_and_respects_resolution() {
        let master = r#"#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="234",URI="https://cdn/audio"
#EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO="234",RESOLUTION=640x360
https://cdn/small
#EXT-X-STREAM-INF:RESOLUTION=1920x1080,AUDIO="233"
https://cdn/wrong-group
#EXT-X-STREAM-INF:RESOLUTION=1920x1080,AUDIO="234"
file:///not-a-stream
#EXT-X-STREAM-INF:RESOLUTION=1280x720,AUDIO="234"
https://cdn/large
"#;
        let tracks = hls_formats(&json!({"videoDetails":{"lengthSeconds":"60"}}), master).unwrap();
        assert!(tracks.segmented);
        assert_eq!(tracks.videos.len(), 2);
        let (video, audio) = tracks.select(1080, false, 0).unwrap();
        assert_eq!(video.url, "https://cdn/large");
        assert_eq!(audio.url, "https://cdn/audio");
        assert_eq!(audio.duration_ms, 60000);
        assert_eq!(tracks.select(480, true, 1).unwrap().0.height, 360);
        assert!(hls_formats(&Value::Null, "#EXTM3U").is_err());
    }

    #[test]
    fn hls_audio_rendition_and_segments() {
        let master = "#EXTM3U\n\
            #EXT-X-MEDIA:URI=\"https://m/itag/233/index.m3u8\",TYPE=AUDIO,GROUP-ID=\"233\",NAME=\"Default\"\n\
            #EXT-X-MEDIA:URI=\"https://m/itag/234/index.m3u8\",TYPE=AUDIO,GROUP-ID=\"234\",NAME=\"Default\",DEFAULT=YES\n\
            #EXT-X-STREAM-INF:BANDWIDTH=149344,CODECS=\"avc1.4D400C,mp4a.40.2\",AUDIO=\"234\"\n\
            https://m/video.m3u8\n";
        assert_eq!(hls_audio_playlist(master, "234", None).as_deref(), Some("https://m/itag/234/index.m3u8"));
        // A track the manifest doesn't name: the group's first.
        assert_eq!(hls_audio_playlist(master, "234", Some("en.4")).as_deref(), Some("https://m/itag/234/index.m3u8"));
        assert_eq!(hls_audio_playlist(master, "140", None), None);
        let media = "#EXTM3U\n#EXT-X-TARGETDURATION:7\n#EXTINF:7.0,\nhttps://s/0\n#EXTINF:7.0,\nhttps://s/1\n#EXTINF:5.04,\nhttps://s/2\n#EXT-X-ENDLIST\n";
        assert_eq!(hls_segments(media), (vec![(0.0, "https://s/0".to_owned()), (7.0, "https://s/1".to_owned()), (14.0, "https://s/2".to_owned())], 19.04));
        // A duration that doesn't read counts as 0 s: the song still plays.
        let odd = "#EXTM3U\n#EXTINF:7.0,\nhttps://s/0\n#EXTINF:abc,\nhttps://s/1\n#EXTINF:5.0,\nhttps://s/2\n#EXT-X-ENDLIST\n";
        assert_eq!(hls_segments(odd), (vec![(0.0, "https://s/0".to_owned()), (7.0, "https://s/1".to_owned()), (7.0, "https://s/2".to_owned())], 12.0));
    }

    #[test]
    fn download_pick_is_the_tallest_playable_url_avc_first() {
        let format = |itag: u64, mime: &str, height: u64, url: Option<String>| {
            let mut f = json!({"itag": itag, "mimeType": mime, "height": height, "width": height * 16 / 9, "fps": 60,
                "initRange": {"start": "0", "end": "740"}, "indexRange": {"start": "741", "end": "2000"}});
            match url {
                Some(u) => f["url"] = json!(u),
                // Ciphered formats carry no plain URL: never downloadable here.
                None => f["signatureCipher"] = json!("s=abc&sp=sig&url=https://x"),
            }
            f
        };
        let formats = [
            format(299, "video/mp4; codecs=\"avc1.64002a\"", 1080, Some("u1080".into())),
            format(315, "video/webm; codecs=\"vp9\"", 2160, Some("u2160vp9".into())),
            format(401, "video/mp4; codecs=\"av01.0.12M.08\"", 2160, Some("u2160av1".into())),
            format(303, "video/mp4; codecs=\"avc1.64002b\"", 2160, None),
        ];
        // No plain 2160 avc1: the tallest avc1 with a URL wins over AV1/VP9
        // 2160 (mp4 in, mp4 out, no transcoding surprises in players).
        let v = pick_download_video(&formats).unwrap();
        assert_eq!((v.url.as_str(), v.height), ("u1080", 1080));
        // With a plain 2160 avc1 present, the download is the full height.
        let mut formats = formats.to_vec();
        formats.push(format(300, "video/mp4; codecs=\"avc1.64002c\"", 2160, Some("u2160avc".into())));
        let v = pick_download_video(&formats).unwrap();
        assert_eq!((v.url.as_str(), v.height), ("u2160avc", 2160));
        // Nothing plain at all: nothing to download.
        let ciphered = [format(303, "video/mp4; codecs=\"avc1.64002b\"", 2160, None)];
        assert!(pick_download_video(&ciphered).is_none());
    }

    #[test]
    fn quick_switch_uses_only_playable_tracks_and_the_video_duration() {
        let mut formats = vec![json!({"itag":251,"url":"audio","contentLength":"12345"})];
        for height in [360, 720, 1080] {
            let mut video = json!({"height":height,"width":height*16/9,"mimeType":"video/mp4",
                "initRange":{"start":"0","end":"20"},"indexRange":{"start":"21","end":"120"}});
            if height != 1080 { video["url"] = json!("video"); }
            formats.push(video);
        }
        let streams = HdFormats::parse(&json!({"streamingData":{"adaptiveFormats":formats},
            "videoDetails":{"lengthSeconds":"54000"}}));
        assert_eq!(streams.videos.iter().map(|v| v.height).collect::<Vec<_>>(), [720,360]);
        let (video, audio) = streams.select(2160, false, 0).unwrap();
        assert_eq!(video.height,720);
        assert_eq!(audio.duration_ms,54_000_000);
        assert_eq!(streams.select(480, false, 0).unwrap().0.height,360);
    }

    #[test]
    fn hd_pick_is_the_tallest_plain_url() {
        let format = |mime: &str, height: u64, fps: u64, url: Option<&str>| {
            let mut f = json!({"mimeType": mime, "height": height, "width": height * 16 / 9, "fps": fps,
                "initRange": {"start": "0", "end": "740"}, "indexRange": {"start": "741", "end": "2000"}});
            match url {
                Some(u) => f["url"] = json!(u),
                None => f["signatureCipher"] = json!("s=abc&sp=sig&url=https://x"),
            }
            f
        };
        let ladder = vec![
            format("video/mp4; codecs=\"avc1.640028\"", 1080, 60, Some("https://x/avc1080")),
            format("video/webm; codecs=\"vp09.00.51.08\"", 2160, 60, Some("https://x/vp9-2160")),
            format("video/mp4; codecs=\"av01.0.12M.08\"", 2160, 60, Some("https://x/av1-2160")),
            format("video/mp4; codecs=\"avc1.640028\"", 720, 60, Some("https://x/avc720")),
            format("video/webm; codecs=\"vp09.00.51.08\"", 2160, 60, None),
        ];
        let pick = pick_hd_video(&ladder).expect("a pick");
        assert_eq!(pick.height, 2160);
        assert_eq!(pick.url, "https://x/vp9-2160", "tallest wins; VP9 over AV1 at equal height/fps; ciphered never picked");
        let short_ladder = vec![
            format("video/mp4; codecs=\"avc1.640028\"", 720, 30, Some("https://x/avc720")),
            format("video/mp4; codecs=\"avc1.640028\"", 1080, 60, Some("https://x/avc1080")),
        ];
        assert_eq!(pick_hd_video(&short_ladder).expect("a pick").url, "https://x/avc1080");
        assert!(pick_hd_video(&[]).is_none());
        let mut choices = [
            format("video/mp4; codecs=avc1", 720, 30, Some("30")),
            format("video/webm; codecs=vp9", 720, 60, Some("60")),
            format("video/mp4; codecs=avc1", 1080, 60, Some("hd")),
        ];
        assert_eq!(pick_hd_limit(&choices, 720).unwrap().url, "60");
        choices[2]["width"] = json!(608);
        assert_eq!(pick_hd_limit(&choices, 720).unwrap().url, "60");
        assert!(pick_hd_limit(&choices, 480).is_none());
    }

    #[test]
    fn video_is_the_tallest_h264_within_the_limit() {
        let format = |itag: u64, mime: &str, height: u64| json!({"itag": itag, "mimeType": mime, "height": height, "width": height * 16 / 9, "url": format!("u{itag}"), "initRange": {"start": "0", "end": "740"}, "indexRange": {"start": "741", "end": "2000"}});
        let formats = [format(137, "video/mp4; codecs=\"avc1.640028\"", 1080), format(136, "video/mp4; codecs=\"avc1.4D401F\"", 720), format(135, "video/mp4; codecs=\"avc1.4D401E\"", 480), format(247, "video/webm; codecs=\"vp9\"", 720), format(398, "video/mp4; codecs=\"av01.0.05M.08\"", 720)];
        let v = pick_video(&formats, 720).unwrap();
        assert_eq!((v.url.as_str(), v.height, v.init_end, v.index), ("u136", 720, 740, (741, 2000)));
        assert_eq!(pick_video(&formats, 480).unwrap().url, "u135");
        assert_eq!(pick_video(&formats, 100), None);
        assert_eq!(pick_video(&formats[3..], 1080), None);
        // The 30 fps one of the same height, whichever comes first.
        let at = |itag: u64, fps: u64| {
            let mut f = format(itag, "video/mp4; codecs=\"avc1.4D401F\"", 720);
            f["fps"] = json!(fps);
            f
        };
        assert_eq!(pick_video(&[at(298, 60), at(136, 30)], 720).unwrap().url, "u136");
        assert_eq!(pick_video(&[at(136, 30), at(298, 60)], 720).unwrap().url, "u136");
    }

    #[test]
    fn a_dubbed_videos_hls_plays_its_own_track() {
        // Shaped as a dubbed video's manifest has it (0e3GPea1Tyg): the dubs first, none default.
        let master = "#EXTM3U\n\
            #EXT-X-MEDIA:URI=\"https://m/234/ar\",TYPE=AUDIO,GROUP-ID=\"234\",LANGUAGE=\"ar\",NAME=\"Arabic - dubbed\",YT-EXT-AUDIO-CONTENT-ID=\"ar.3\",DEFAULT=NO\n\
            #EXT-X-MEDIA:URI=\"https://m/234/en\",TYPE=AUDIO,GROUP-ID=\"234\",LANGUAGE=\"en-US\",NAME=\"American English - original\",YT-EXT-AUDIO-CONTENT-ID=\"en-US.4\",DEFAULT=NO\n";
        assert_eq!(hls_audio_playlist(master, "234", Some("en-US.4")).as_deref(), Some("https://m/234/en"));
        assert_eq!(hls_audio_playlist(master, "234", None).as_deref(), Some("https://m/234/ar"));
        // One without a URI, first: skipped.
        let uriless = format!("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"234\",NAME=\"Muxed\"\n{master}");
        assert_eq!(hls_audio_playlist(&uriless, "234", None).as_deref(), Some("https://m/234/ar"));
    }

    #[test]
    fn a_dubbed_video_plays_its_original_track() {
        // xtags as YouTube sends them for 0e3GPea1Tyg: acont=dubbed:lang=ar, acont=original:lang=en-US.
        let (dub, original) = ("Cg8KBWFjb250EgZkdWJiZWQKCgoEbGFuZxICYXI", "ChEKBWFjb250EghvcmlnaW5hbAoNCgRsYW5nEgVlbi1VUw");
        assert!(is_original(original) && !is_original(dub) && !is_original("not base64!"));
        let f = |itag: u64, xtags: Option<&str>, id: &str, default: bool| {
            let mut f = json!({"itag": itag, "url": format!("https://a/{itag}/{id}"), "audioTrack": {"id": id, "audioIsDefault": default}});
            if let Some(x) = xtags {
                f["xtags"] = json!(x);
            }
            f
        };
        let dubbed = [f(140, Some(dub), "ar.3", false), f(140, Some(original), "en-US.4", true), f(251, Some(dub), "ar.3", true), f(251, Some(original), "en-US.4", false)];
        assert_eq!(audio_format(&dubbed, 140).unwrap()["url"], "https://a/140/en-US.4");
        // The original even where a dub is marked default.
        assert_eq!(audio_format(&dubbed, 251).unwrap()["url"], "https://a/251/en-US.4");
        // Without xtags, the default track.
        let untagged = [f(140, None, "ar.3", false), f(140, None, "en.4", true)];
        assert_eq!(audio_format(&untagged, 140).unwrap()["url"], "https://a/140/en.4");
        // A song with one track: its only format, as before.
        let song = [json!({"itag": 140, "url": "https://a/140"})];
        assert_eq!(audio_format(&song, 140).unwrap()["url"], "https://a/140");
        assert_eq!(audio_format(&song, 251), None);
    }

    #[test]
    fn video_audio_profiles_prioritize_full_quality_before_low_rate_fallbacks() {
        assert_eq!(video_audio_tags(0,false)[..3],[141,251,140]);
        assert_eq!(video_audio_tags(1,false)[0],140);
        assert_eq!(video_audio_tags(2,false)[0],249);
        assert_eq!(video_audio_tags(2,true)[0],139);
    }

    #[test]
    fn pick_audio_prefers_opus_then_aac() {
        let resp = json!({
            "streamingData": {
                "adaptiveFormats": [
                    {"itag": 139, "url": "https://a/139", "contentLength": "1126625", "approxDurationMs": "182000"},
                    {"itag": 251, "url": "https://a/251", "contentLength": "2200000", "approxDurationMs": "182000"}
                ]
            }
        });
        let opus = pick_audio(&resp, "seTbuUPzwFw", Want::Play, "visionOS").unwrap();
        assert_eq!((opus.url.as_str(), opus.size, opus.opus), ("https://a/251", 2_200_000, true));
        let aac = pick_audio(&resp, "seTbuUPzwFw", Want::Aac, "iOS Producer").unwrap();
        assert_eq!((aac.url.as_str(), aac.size, aac.opus), ("https://a/139", 1_126_625, false));
    }
}
