//! YouTube (the video site) pages, read from the InnerTube responses
//! youtube.com itself gets (see `ytmapi::Api::call_youtube`): the home feed
//! first. Parsing lives here, transport in `ytmapi.rs`, like `ytm.rs` is
//! for YouTube Music.

use serde_json::json;

use crate::model::Thumb;
use crate::ytmapi::Api;

mod discovery;
mod paging;
mod subscriptions;
pub mod topics;
pub use paging::{More, load_more, ShortPager, ShortBatch, ShelfRequest};
pub use discovery::{SearchPage, SearchQuery};
#[cfg(test)]
use discovery::more;

/// Independent loads on a YouTube screen. A new suggestion cannot supersede playback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Feed,
    More,
    Preview,
    Shelf,
    Rating,
    Comments(u64),
    Suggestions,
    Watch,
    Stream,
}

impl Slot {
    /// These replies can reconcile changes on a retained Watch page. Never
    /// cancel an already submitted write just because its view disappears.
    pub fn survives_switch(self) -> bool {
        matches!(self, Self::Comments(_) | Self::Rating)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub slot: Slot,
    pub service: u64,
    pub account: u64,
    pub sequence: u64,
}

/// What a browse/search page answered: its videos, plus the notice in
/// place of videos when there are none (a signed-out home feed answers
/// with a "Try searching to get started" nudge, not videos).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeFeed {
    pub items: Vec<VideoItem>,
    pub notice: Option<String>,
    pub discover: bool,
    pub topics: Vec<(String, topics::Topic)>,
    pub public_topic: bool,
    pub shelf: ShortPager,
    pub next: Option<String>,
    pub failed_more: bool,
    pub mix_offset: Option<u8>,
    pub subscribed_channels: Option<Vec<String>>,
    pub subscription_feed: bool,
    pub manual_more: bool,
}

/// Native video destinations. Only library pages require the shared sign-in.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Section {
    History,
    Subscriptions,
    You,
    Playlists,
    WatchLater,
    Liked,
    Channel(String),
    Playlist(String),
    Downloads,
}

impl Section {
    pub fn private(&self) -> bool {
        matches!(self, Self::History | Self::Subscriptions | Self::You | Self::Playlists | Self::WatchLater | Self::Liked)
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::History => crate::tr!("yt-history"),
            Self::Subscriptions => crate::tr!("yt-subscriptions"),
            Self::You => crate::tr!("yt-you"),
            Self::Playlists => crate::tr!("nav-playlists"),
            Self::WatchLater => crate::tr!("yt-watch-later"),
            Self::Liked => crate::tr!("yt-liked"),
            Self::Channel(_) => crate::tr!("yt-channel"),
            Self::Playlist(_) => crate::tr!("yt-playlist"),
            Self::Downloads => crate::tr!("settings-downloads"),
        }
    }

    pub async fn load(&self, api: &Api, auth: bool) -> anyhow::Result<BrowsePage> {
        let id = match self {
            Self::History => "FEhistory".into(),
            Self::Subscriptions => "FEsubscriptions".into(),
            Self::You => "FElibrary".into(),
            Self::Playlists => "FEplaylist_aggregation".into(),
            Self::WatchLater => "VLWL".into(),
            Self::Liked => "VLLL".into(),
            Self::Channel(id) => id.clone(),
            Self::Playlist(id) => format!("VL{id}"),
            Self::Downloads => unreachable!("download records are local"),
        };
        let body = json!({"browseId":id});
        let data = if self.private() {
            api.call_youtube_signed_in("browse", body).await?
        } else {
            api.call_youtube("browse", body, auth).await?
        };
        let name = data.pointer("/metadata/channelMetadataRenderer/title")
            .or_else(|| data.pointer("/metadata/playlistMetadataRenderer/title"))
            .and_then(|v| v.as_str()).map(str::to_owned);
        let mut lists = Vec::new();
        if matches!(self, Self::You | Self::Playlists | Self::Channel(_)) {
            playlists(&data["contents"], &mut lists);
        }
        let mut feed = paging::browse(&data);
        feed.subscription_feed = *self == Self::Subscriptions;
        // Some signed-in pages contain only the initial continuation marker.
        for _ in 0..2 {
            if !feed.items.is_empty() || !lists.is_empty() {
                break;
            }
            let Some(next) = feed.following() else { break };
            let page = load_more(api, next, auth).await?;
            if feed.subscription_feed {
                feed.append(page);
            } else {
                if page.next == feed.next && page.items.is_empty() {
                    break;
                }
                feed = page;
            }
        }
        if feed.subscription_feed && feed.items.is_empty() && feed.next.is_none() {
            feed.append(subscriptions::fallback(api).await?);
        }
        Ok(BrowsePage { name, lists, feed })
    }
}

#[derive(Clone, Debug)]
pub struct BrowsePage {
    pub name: Option<String>,
    pub lists: Vec<(String, String)>,
    pub feed: HomeFeed,
}

fn playlists(value: &serde_json::Value, out: &mut Vec<(String, String)>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, entry) in map {
                let (id, title) = match key.as_str() {
                    "playlistRenderer" | "gridPlaylistRenderer" => (entry["playlistId"].as_str(), text_of(&entry["title"])),
                    "lockupViewModel" if entry["contentType"].as_str().is_some_and(|s| s.ends_with("PLAYLIST")) => {
                        let title = entry.pointer("/metadata/lockupMetadataViewModel/title/content")
                            .or_else(|| entry.pointer("/metadata/title/content"))
                            .and_then(|s| s.as_str()).map(str::to_owned);
                        (entry["contentId"].as_str(), title)
                    }
                    _ => { playlists(entry, out); continue; }
                };
                if let (Some(id), Some(title)) = (id, title)
                    && !id.is_empty() && !out.iter().any(|(key, _)| key == id)
                {
                    out.push((id.to_owned(), title));
                }
            }
        }
        serde_json::Value::Array(items) => {
            for entry in items {playlists(entry, out);}
        }
        _ => {}
    }
}

/// The signed-out (or signed-in, when `auth`) YouTube home feed:
/// `FEwhat_to_watch` from youtube.com's WEB client.
pub async fn home(api: &Api, auth: bool) -> anyhow::Result<HomeFeed> {
    let v = api.call_youtube("browse", json!({ "browseId": "FEwhat_to_watch" }), auth).await?;
    let mut feed = paging::browse(&v);
    feed.topics = topics::parse(&v);
    for _ in 0..2 {
        if feed.items.iter().filter(|it| !it.short).count() >= 6 { break; }
        let Some(token) = feed.next.clone() else { break };
        let Ok(next) = load_more(api, More::Browse(token), auth).await else { break };
        feed.append(next);
    }
    if feed.items.iter().filter(|it| !it.short).count() >= 6 {
        return Ok(feed);
    }
    discovery::discover(api, feed).await
}

/// YouTube search results, same renderer shapes as the home feed.
pub async fn search(api: &Api, query: &str, auth: bool) -> anyhow::Result<HomeFeed> {
    let v = api.call_youtube("search", json!({ "query": query }), auth).await?;
    Ok(parse_home(&v))
}

/// Both search clients can return ordinary videos even for a Shorts query.
/// Only use entries identified by YouTube as Shorts.
pub async fn shorts(api: &Api, query: &str, auth: bool) -> anyhow::Result<Vec<VideoItem>> {
    if let Ok(mut feed) = search(api, query, auth).await {
        feed.items.retain(|it| it.short);
        if !feed.items.is_empty() {
            return Ok(feed.items);
        }
    }
    let v = api.call_youtube_android("search", json!({ "query": query })).await?;
    let mut items = parse_home(&v).items;
    items.retain(|video| video.short);
    Ok(items)
}

fn rating_for(v:&serde_json::Value,id:&str)->Option<crate::ytm::SongRating>{
    use crate::ytm::SongRating as R;
    let own=find_first(v,"videoPrimaryInfoRenderer")?;
    let like=find_first(own,"likeButtonViewModel").or_else(||find_first(own,"likeButtonRenderer"))?;
    if like.pointer("/target/videoId").and_then(|s|s.as_str()).is_some_and(|v|v!=id){return None;}
    let key=find_first(like,"likeStatusEntityKey").and_then(|v|v.as_str());
    let updated=key.and_then(|key|v.pointer("/frameworkUpdates/entityBatchUpdate/mutations")?.as_array()?.iter().rev()
        .map(|m|&m["payload"]["likeStatusEntity"]).find(|e|e["key"]==key).map(|e|&e["likeStatus"]));
    match updated.or_else(||find_first(like,"likeStatus"))?.as_str()? {
        "LIKE"=>Some(R::Like),"DISLIKE"=>Some(R::Dislike),"INDIFFERENT"=>Some(R::Indifferent),_=>None
    }
}

pub async fn rate(api:&Api,id:&str,rating:crate::ytm::SongRating)->anyhow::Result<()>{
    use crate::ytm::SongRating as R;
    let method=match rating{R::Like=>"like/like",R::Dislike=>"like/dislike",R::Indifferent=>"like/removelike"};
    let result=api.call_youtube_signed_in(method,json!({"target":{"videoId":id}})).await?;
    anyhow::ensure!(result.get("error").is_none() && result["status"].as_str().is_none_or(|s|s.ends_with("SUCCEEDED")),"rating refused");
    // An acknowledgment with no matching button state is not enough.
    let status=api.call_youtube_signed_in("next",json!({"videoId":id})).await?;
    anyhow::ensure!(rating_for(&status,id)==Some(rating),"rating unconfirmed");
    Ok(())
}

/// A watch page: the video's own facts plus its up-next list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WatchPage {
    pub video_id: String,
    pub title: String,
    pub views: Option<String>,
    pub published: Option<String>,
    pub channel: Option<String>,
    pub channel_id: Option<String>,
    pub subscribers: Option<String>,
    pub comments: Option<String>,
    pub avatar: Vec<Thumb>,
    /// Plain-text description body (empty when the answer carries none).
    pub description: String,
    /// The current video's own thumbnails (its lockup, before up-next drops it).
    pub thumbs: Vec<Thumb>,
    pub up_next: Vec<VideoItem>,
    pub related_next: Option<String>,
    pub related_failed: bool,
    pub rating: Option<crate::ytm::SongRating>,
}

/// The watch page for one video (`next` on the WEB client).
pub async fn watch(api: &Api, video_id: &str, auth: bool) -> anyhow::Result<WatchPage> {
    let v = api
        .call_youtube("next", json!({ "videoId": video_id }), auth)
        .await?;
    Ok(parse_watch(&v, video_id))
}

fn comment_page(v: &serde_json::Value) -> Option<String> {
    let root = &v["contents"];
    let watch = root.get("twoColumnWatchNextResults").or_else(|| root.get("twoColumnWatchNextResultsRenderer"))?;
    let sections = watch.pointer("/results/results/contents")?.as_array()?;
    sections.iter().find_map(|item| {
        let section = &item["itemSectionRenderer"];
        if section["targetId"] != "comments-section" && section["sectionIdentifier"] != "comment-item-section" {
            return None;
        }
        section["contents"].as_array()?.iter().find_map(|row| {
            row.pointer("/continuationItemRenderer/continuationEndpoint/continuationCommand/token")?
                .as_str().filter(|s| !s.is_empty()).map(str::to_owned)
        })
    })
}

/// Parse a `next` answer: primary/secondary info for the facts,
/// lockups for up-next (the current video's own lockup dropped).
pub fn parse_watch(v: &serde_json::Value, video_id: &str) -> WatchPage {
    let primary = find_first(v, "videoPrimaryInfoRenderer");
    let secondary = find_first(v, "videoSecondaryInfoRenderer");
    let owner = secondary.and_then(|s| s.pointer("/owner/videoOwnerRenderer"));
    let related = v.pointer("/contents/twoColumnWatchNextResults/secondaryResults")
        .or_else(|| v.pointer("/contents/twoColumnWatchNextResultsRenderer/secondaryResults"));
    let related_feed = related.map(paging::browse).unwrap_or_default();
    let mut items = related_feed.items;
    let thumbs = items
        .iter()
        .find(|it| it.id == video_id)
        .map(|it| it.thumbs.clone())
        .unwrap_or_default();
    items.retain(|it| it.id != video_id);
    let up_next = items;
    WatchPage {
        video_id: video_id.to_owned(),
        comments: comment_page(v),
        title: primary.and_then(|p| text_of(&p["title"])).unwrap_or_default(),
        views: primary.and_then(|p| {
            text_of(p.pointer("/viewCount/videoViewCountRenderer/viewCount")?)
        }),
        published: primary
            .and_then(|p| text_of(&p["dateText"]).or_else(|| text_of(&p["relativeDateText"]))),
        description: find_first(v, "expandableVideoDescriptionBodyRenderer")
            .and_then(|d| d.pointer("/attributedDescriptionBodyText/content"))
            .and_then(|c| c.as_str())
            .unwrap_or_default()
            .to_owned(),
        channel: owner.and_then(|o| text_of(&o["title"])),
        channel_id: owner.and_then(|o| run_browse_id(o).or_else(|| byline(&o["title"]).1)),
        avatar: owner.map(|o| thumbs_from(&o["thumbnail"]["thumbnails"])).unwrap_or_default(),
        subscribers: owner.and_then(|o| text_of(&o["subscriberCountText"])),
        thumbs,
        up_next,
        related_next: related_feed.next,
        related_failed: false,
        rating: rating_for(v,video_id),
    }
}

/// One finished video download, as the Downloads page lists it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DlEntry {
    pub video_id: String,
    pub title: String,
    pub path: String,
    pub height: u32,
}

/// One download job this session, as reported by the backend.
#[derive(Clone, Debug, PartialEq)]
pub struct DlJob {
    pub video_id: String,
    pub title: String,
    pub message: String,
    pub percent: Option<f64>,
    pub done: bool,
    pub path: Option<String>,
    pub height: u32,
    /// Sound and picture merged into one file (ffmpeg was there).
    pub merged: bool,
}

fn dl_file(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("yt-downloads.json")
}

/// Every finished video download on record (newest last).
pub fn downloads_list(data_dir: &std::path::Path) -> Vec<DlEntry> {
    std::fs::read(dl_file(data_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Remember a finished download (re-downloading replaces its entry).
pub fn record_download(data_dir: &std::path::Path, video_id: &str, title: &str, path: &std::path::Path, height: u32) {
    let mut entries = downloads_list(data_dir);
    entries.retain(|e| e.video_id != video_id);
    entries.push(DlEntry {
        video_id: video_id.to_owned(),
        title: title.to_owned(),
        path: path.display().to_string(),
        height,
    });
    let _ = std::fs::create_dir_all(data_dir);
    if let Ok(bytes) = serde_json::to_vec(&entries) {
        let _ = std::fs::write(dl_file(data_dir), bytes);
    }
}

/// The first value stored under `key`, depth-first.
fn find_first<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    match node {
        serde_json::Value::Object(map) => {
            if let Some(found) = map.get(key) {
                return Some(found);
            }
            map.values().find_map(|val| find_first(val, key))
        }
        serde_json::Value::Array(items) => items.iter().find_map(|n| find_first(n, key)),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    pub title: String,
    pub start: u32,
    pub thumbs: Vec<Thumb>,
}

fn chapters(video: &serde_json::Value, id: &str) -> Vec<Chapter> {
    let cards = video.pointer("/expandableMetadata/expandableMetadataRenderer/expandedContent/horizontalCardListRenderer/cards");
    cards.and_then(|v|v.as_array()).into_iter().flatten().enumerate().filter_map(|(index, card)| {
        let marker = &card["macroMarkersListItemRenderer"];
        let endpoint = &marker["onTap"]["watchEndpoint"];
        if endpoint["videoId"].as_str() != Some(id) { return None; }
        let start = match endpoint["startTimeSeconds"].as_u64() {
            Some(value) => u32::try_from(value).ok()?,
            None if index == 0 => 0,
            None => return None,
        };
        Some(Chapter { start, title: text_of(&marker["title"])?, thumbs: thumbs_from(&marker["thumbnail"]["thumbnails"]) })
    }).collect()
}

/// One video in a feed: a thumbnail, a title, and the byline around it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoItem {
    /// The video id (`watch?v=…`).
    pub id: String,
    pub title: String,
    pub channel: Option<String>,
    /// The channel's browse id (`UC…`) when the byline carries one.
    pub channel_id: Option<String>,
    pub avatar: Vec<Thumb>,
    pub summary: Option<String>,
    pub chapters: Vec<Chapter>,
    pub progress: Option<u8>,
    /// As written by YouTube ("1.2M views"), not a number.
    pub views: Option<String>,
    /// As written by YouTube ("3 years ago").
    pub published: Option<String>,
    /// As written by YouTube ("9:56").
    pub duration: Option<String>,
    pub thumbs: Vec<Thumb>,
    /// Only true for a Short identified by its endpoint, badge or renderer.
    pub short: bool,
}

/// A browse page's videos, in feed order.
///
/// Walks the whole response for `videoRenderer`s (the classic shape) and
/// `lockupViewModel`s (the current one), in document order, keeping the
/// first of each video id: feeds repeat videos across shelves, and the
/// same response can nest a renderer inside containers we don't model.
pub fn parse_home(v: &serde_json::Value) -> HomeFeed {
    fn walk(node: &serde_json::Value, out: &mut Vec<VideoItem>, seen: &mut std::collections::HashSet<String>) {
        match node {
            serde_json::Value::Object(map) => {
                for (k, val) in map {
                    let item = match k.as_str() {
                        "playlistRenderer" | "gridPlaylistRenderer" | "channelRenderer" | "adSlotRenderer" => continue,
                        "videoRenderer" | "gridVideoRenderer" | "videoWithContextRenderer" | "videoCardRenderer" => video_renderer(val),
                        "playlistVideoRenderer" if val["isPlayable"] != false => video_renderer(val),
                        "lockupViewModel" => lockup(val),
                        "compactVideoRenderer" => compact_renderer(val),
                        "reelVideoRenderer" => reel_renderer(val),
                        "shortsLockupViewModel" | "shortsLockupViewModelV2" => short_lockup(val),
                        _ => None,
                    };
                    if let Some(it) = item
                        && seen.insert(it.id.clone())
                    {
                        out.push(it);
                    }
                    walk(val, out, seen);
                }
            }
            serde_json::Value::Array(items) => {
                for it in items {
                    walk(it, out, seen);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(v, &mut out, &mut std::collections::HashSet::new());
    HomeFeed { items: out, notice: find_notice(v), ..Default::default() }
}

/// A feed nudge's title + subtitle ("Try searching to get started" …),
/// when the page answered with one instead of videos.
fn find_notice(node: &serde_json::Value) -> Option<String> {
    match node {
        serde_json::Value::Object(map) => {
            for (k, val) in map {
                if k == "feedNudgeRenderer" {
                    let title = text_of(&val["title"]).unwrap_or_default();
                    let sub = text_of(&val["subtitle"]).unwrap_or_default();
                    let both = format!("{title} {sub}").trim().to_owned();
                    if !both.is_empty() {
                        return Some(both);
                    }
                }
                if let Some(found) = find_notice(val) {
                    return Some(found);
                }
            }
            None
        }
        serde_json::Value::Array(items) => items.iter().find_map(find_notice),
        _ => None,
    }
}

/// The text of a `runs`/`simpleText`/`content` node, joined like YouTube joins it.
fn text_of(node: &serde_json::Value) -> Option<String> {
    if let Some(s) = node.as_str() {
        return Some(s.to_owned());
    }
    if let Some(runs) = node["runs"].as_array() {
        let joined: String = runs.iter().filter_map(|r| r["text"].as_str()).collect();
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    node["text"]
        .as_str()
        .or_else(|| node["simpleText"].as_str())
        .or_else(|| node["content"].as_str())
        .map(str::to_owned)
}

fn thumbs_from(arr: &serde_json::Value) -> Vec<Thumb> {
    arr.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| {
                    if let Some(url) = t.as_str() {
                        return Some(Thumb { url: url.to_owned(), width: 0, height: 0 });
                    }
                    let url = t["url"].as_str()?;
                    Some(Thumb {
                        url: url.to_owned(),
                        width: t["width"].as_u64().unwrap_or(0) as u32,
                        height: t["height"].as_u64().unwrap_or(0) as u32,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The browse id a byline run opens, when it carries a navigation endpoint.
fn run_browse_id(run: &serde_json::Value) -> Option<String> {
    run["navigationEndpoint"]["browseEndpoint"]["browseId"]
        .as_str()
        .map(str::to_owned)
}

fn byline(node: &serde_json::Value) -> (Option<String>, Option<String>) {
    let run = &node["runs"][0];
    (text_of(run).filter(|s| !s.is_empty()), run_browse_id(run))
}

fn video_renderer(r: &serde_json::Value) -> Option<VideoItem> {
    let id = r["videoId"].as_str()?.to_owned();
    let title = text_of(&r["title"])?;
    let (channel, channel_id) = byline(&r["longBylineText"]);
    let (channel, channel_id) = if channel.is_none() {
        byline(&r["shortBylineText"])
    } else {
        (channel, channel_id)
    };
    Some(VideoItem {
        chapters: chapters(r, &id),
        id,
        title,
        channel,
        channel_id,
        views: text_of(&r["shortViewCountText"]).or_else(|| text_of(&r["viewCountText"])),
        published: text_of(&r["publishedTimeText"]),
        duration: text_of(&r["lengthText"]),
        thumbs: thumbs_from(&r["thumbnail"]["thumbnails"]),
        avatar: thumbs_from(&r["channelThumbnailSupportedRenderers"]["channelThumbnailWithLinkRenderer"]["thumbnail"]["thumbnails"]),
        summary: text_of(&r["detailedMetadataSnippets"][0]["snippetText"]).or_else(|| text_of(&r["descriptionSnippet"])),
        progress: progress(r),
        short: r["navigationEndpoint"]["reelWatchEndpoint"].is_object()
            || r["thumbnailOverlays"].as_array().is_some_and(|overlays| overlays.iter().any(|o| {
                o["thumbnailOverlayTimeStatusRenderer"]["style"] == "SHORTS"
            })),
    })
}

fn compact_renderer(r: &serde_json::Value) -> Option<VideoItem> {
    video_renderer(r)
}

fn progress(node: &serde_json::Value) -> Option<u8> {
    let n = find_first(node, "percentDurationWatched")
        .or_else(|| find_first(node, "progressBarValue"))?.as_u64()?;
    Some(n.min(100) as u8)
}

fn short_lockup(node: &serde_json::Value) -> Option<VideoItem> {
    let endpoint = find_first(node, "reelWatchEndpoint")?;
    let metadata = &node["overlayMetadata"];
    Some(VideoItem {
        id: endpoint["videoId"].as_str()?.to_owned(),
        title: metadata["primaryText"]["content"].as_str().or_else(|| node["accessibilityText"].as_str())?.to_owned(),
        views: metadata["secondaryText"]["content"].as_str().map(str::to_owned),
        thumbs: [
            node.pointer("/thumbnailViewModel/thumbnailViewModel/image/sources"),
            node.pointer("/thumbnailViewModel/image/sources"),
            node.pointer("/thumbnail/sources"),
            endpoint.pointer("/thumbnail/thumbnails"),
        ].into_iter().flatten().map(thumbs_from).find(|v|!v.is_empty()).unwrap_or_default(),
        short: true,
        ..Default::default()
    })
}

/// A `reelVideoRenderer`: a Short on a home shelf (signed-in feeds).
fn reel_renderer(r: &serde_json::Value) -> Option<VideoItem> {
    let id = r["videoId"]
        .as_str()
        .or_else(|| r["navigationEndpoint"]["reelWatchEndpoint"]["videoId"].as_str())
        .or_else(|| r["navigationEndpoint"]["watchEndpoint"]["videoId"].as_str())?
        .to_owned();
    let title = text_of(&r["headline"])
        .or_else(|| r["accessibility"]["accessibilityData"]["label"].as_str().map(str::to_owned))?;
    Some(VideoItem {
        id,
        title,
        channel: None,
        channel_id: None,
        views: text_of(&r["viewCountText"]),
        published: None,
        duration: None,
        thumbs: thumbs_from(&r["thumbnail"]["thumbnails"]),
        short: true,
        ..Default::default()
    })
}

/// A lockup's duration badge ("3:33") — the first badge text shaped like a time.
fn badge_duration(node: &serde_json::Value) -> Option<String> {
    match node {
        serde_json::Value::Object(map) => {
            for (k, val) in map {
                if k == "badgeViewModel"
                    && let Some(t) = val["text"]["content"].as_str()
                    && t.contains(':')
                    && t.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.' || c == ' ')
                {
                    return Some(t.to_owned());
                }
                if let Some(found) = badge_duration(val) {
                    return Some(found);
                }
            }
            None
        }
        serde_json::Value::Array(items) => items.iter().find_map(badge_duration),
        _ => None,
    }
}

fn lockup(l: &serde_json::Value) -> Option<VideoItem> {
    // Lockups also model playlists/channels in some shelves; a video feed
    // takes the VIDEO ones (`VIDEO` on home, `LOCKUP_CONTENT_TYPE_VIDEO`
    // on watch up-next).
    let ct_short = l["contentType"].as_str().is_some_and(|ct| ct.contains("SHORT"));
    if let Some(ct) = l["contentType"].as_str()
        && !ct.ends_with("VIDEO")
        && !ct_short
    {
        return None;
    }
    let id = l["contentId"].as_str().or_else(|| find_first(l, "watchEndpoint")?["videoId"].as_str())?.to_owned();
    // Two lockup nestings exist: home/search put title+rows directly under
    // `metadata`; watch up-next wraps them in
    // `metadata.lockupMetadataViewModel` with rows at
    // `metadata.contentMetadataViewModel.metadataRows[].metadataParts[]`.
    let meta = l.pointer("/metadata/lockupMetadataViewModel").unwrap_or(&l["metadata"]);
    let title = text_of(&meta["title"]).or_else(|| text_of(&l["title"]))?;
    let rows: Vec<Vec<serde_json::Value>> = meta["metadataRowContainer"]["rows"]
        .as_array()
        .map(|rs| {
            rs.iter()
                .filter_map(|r| r["parts"].as_array().cloned())
                .collect()
        })
        .or_else(|| {
            meta.pointer("/metadata/contentMetadataViewModel/metadataRows")
                .and_then(|rs| rs.as_array())
                .map(|rs| {
                    rs.iter()
                        .filter_map(|r| r["metadataParts"].as_array().cloned())
                        .collect()
                })
        })
        .unwrap_or_default();
    let first_part = |row: &Vec<serde_json::Value>| row.first().cloned();
    let (mut channel, mut channel_id) = match rows.first().and_then(first_part) {
        Some(part) => {
            let id = part["commandRuns"][0]["onTap"]["innertubeCommand"]["browseEndpoint"]["browseId"]
                .as_str()
                .or_else(|| part["commandRuns"][0]["browseEndpoint"]["browseId"].as_str())
                .map(str::to_owned);
            (part["text"]["content"].as_str().map(str::to_owned), id)
        }
        None => (None, None),
    };
    if channel_id.is_none() {
        // Watch-shaped lockups carry the channel endpoint on the avatar.
        if let Some(be) = find_first(&meta["image"], "browseEndpoint") {
            channel_id = be["browseId"].as_str().map(str::to_owned);
        }
        if channel.is_none() {
            channel = meta["image"]["decoratedAvatarViewModel"]["a11yLabel"]
                .as_str()
                .and_then(|s| s.strip_prefix("Go to channel "))
                .map(str::to_owned);
        }
    }
    let (mut views, mut published) = (None, None);
    for row in rows.iter().skip(1) {
        for part in row {
            let text = part["text"]["content"].as_str().unwrap_or_default();
            if text.contains("view") {
                views = Some(text.to_owned());
            } else if text.contains("ago") || text.contains("stream") {
                published = Some(text.to_owned());
            }
        }
    }
    Some(VideoItem {
        id,
        title,
        channel,
        channel_id,
        views,
        published,
        duration: badge_duration(l),
        thumbs: thumbs_from(&l["contentImage"]["thumbnailViewModel"]["image"]["sources"]),
        avatar: thumbs_from(&meta["image"]["decoratedAvatarViewModel"]["avatar"]["avatarViewModel"]["image"]["sources"]),
        summary: None,
        chapters: Vec::new(),
        progress: progress(l),
        short: ct_short,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rating_is_bound_to_the_selected_owners_button() {
        let data=json!({"videoPrimaryInfoRenderer":{"likeButtonViewModel":{"likeStatusEntityKey":"mine"}},
            "frameworkUpdates":{"entityBatchUpdate":{"mutations":[
                {"payload":{"likeStatusEntity":{"key":"mine","likeStatus":"DISLIKE"}}},
                {"payload":{"likeStatusEntity":{"key":"other","likeStatus":"LIKE"}}}
            ]}}});
        assert_eq!(rating_for(&data,"vid"),Some(crate::ytm::SongRating::Dislike));
        assert_eq!(rating_for(&json!({"videoPrimaryInfoRenderer":{"likeButtonRenderer":{"target":{"videoId":"other"},"likeStatus":"LIKE"}}}),"vid"),None);
    }

    #[test]
    fn nested_playlist_samples_are_not_standalone_search_results() {
        let data = json!([
            {"playlistRenderer":{"playlistId":"PL1","videos":[{"videoRenderer":{"videoId":"sample","title":{"simpleText":"A"}}}]}},
            {"videoRenderer":{"videoId":"result","title":{"simpleText":"B"}}}
        ]);
        assert_eq!(parse_home(&data).items.iter().map(|v| &v.id).collect::<Vec<_>>(), ["result"]);
    }

    #[tokio::test]
    #[ignore]
    async fn live_reference_query() {
        let dir = std::env::temp_dir().join("youtify-yt-live-test");
        std::fs::create_dir_all(&dir).unwrap();
        let api = Api::new(&dir);
        let query = SearchQuery::from("soem good vibes music");
        let page = query.load(&api, false).await.unwrap();
        assert!(!page.feed.items.is_empty());
        assert!(!page.groups.is_empty());
        assert!(page.feed.items.iter().filter(|i|i.short).all(|i|!i.thumbs.is_empty()));
        let first = page.chips.iter().find(|chip| !chip.selected).expect("filter");
        let changed = first.target.load(&api, false).await.unwrap();
        assert!(!changed.feed.items.is_empty());
        let next = more(&api, page.feed.next.as_ref().unwrap(), false).await.unwrap();
        assert!(!next.items.is_empty());
    }

    #[tokio::test]
    #[ignore]
    async fn live_home_includes_videos_and_a_short_shelf() {
        let dir = std::env::temp_dir().join("youtify-yt-live-test");
        std::fs::create_dir_all(&dir).unwrap();
        let api = Api::new(&dir);
        let feed = home(&api, false).await.unwrap();
        assert!(feed.items.iter().any(|i| !i.short));
        assert!(feed.items.iter().any(|i| i.short));
    }

    #[test]
    fn playlist_rows_have_a_watch_target_but_private_entries_do_not() {
        let row = |id, playable| json!({"playlistVideoRenderer":{
            "title":{"simpleText":"My video"}, "videoId":id, "isPlayable": playable
        }});
        let feed = parse_home(&json!([row("one",true), row("hidden",false)]));
        assert_eq!(feed.items.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["one"]);
    }

    #[test]
    fn playlist_lockups_are_distinct_from_videos_and_channels() {
        let data = json!([
            {"lockupViewModel":{"contentType":"LOCKUP_CONTENT_TYPE_PLAYLIST","contentId":"PL1","metadata":{"lockupMetadataViewModel":{"title":{"content":"First"}}}}},
            {"playlistRenderer":{"playlistId":"PL1","title":{"simpleText":"Again"}}},
            {"lockupViewModel":{"contentType":"LOCKUP_CONTENT_TYPE_CHANNEL","contentId":"UC123","metadata":{"title":{"content":"Uploader"}}}},
            {"playlistRenderer":{"playlistId":"PL2","title":{"simpleText":"Second"}}}
        ]);
        let mut lists = Vec::new();
        playlists(&data, &mut lists);
        assert_eq!(lists, [("PL1".into(), "First".into()), ("PL2".into(), "Second".into())]);
        assert!(parse_home(&data).items.is_empty());
    }

    #[test]
    fn video_comments_do_not_use_the_up_next_continuation() {
        let continuation = |key| json!({"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":key}}}});
        let data = json!({"contents":{"twoColumnWatchNextResults":{
            "secondaryResults": [continuation("related")],
            "results":{"results":{"contents":[
                {"itemSectionRenderer":{"contents":[continuation("unrelated")]}},
                {"itemSectionRenderer":{"targetId":"comments-section","contents":[continuation("threads")]}}
            ]}}
        }}});
        assert_eq!(parse_watch(&data, "one").comments.as_deref(), Some("threads"));
        assert!(parse_watch(&continuation("other"), "two").comments.is_none());
    }

    #[test]
    fn chapter_actions_keep_the_explicit_time_and_ignore_other_video_ids() {
        let marker = |id, at| json!({"macroMarkersListItemRenderer":{
            "title":{"simpleText":"Chapter"},
            "timeDescription":{"simpleText":"1:23"},
            "onTap":{"watchEndpoint":{"videoId":id,"startTimeSeconds":at}}
        }});
        let row = json!({"videoId":"one","title":{"simpleText":"Title"},"expandableMetadata":{
            "expandableMetadataRenderer":{"expandedContent":{"horizontalCardListRenderer":{"cards":[
                marker("one",0),marker("one",83),marker("other",85)
            ]}}}
        }});
        let video = video_renderer(&row).unwrap();
        assert_eq!(video.chapters.iter().map(|c|c.start).collect::<Vec<_>>(), [0,83]);
    }

    #[test]
    fn creator_comes_from_the_owner_and_not_a_related_video() {
        let watch = parse_watch(&json!({"videoSecondaryInfoRenderer":{"owner":{"videoOwnerRenderer":{
            "title":{"runs":[{"text":"A","navigationEndpoint":{"browseEndpoint":{"browseId":"UC1"}}}]}
        }}}}),"video");
        assert_eq!(watch.channel_id.as_deref(),Some("UC1"));
    }

    #[test]
    fn nested_shorts_thumbnails_are_available_for_the_shelf() {
        let v=json!({"shortsLockupViewModelV2":{
            "overlayMetadata":{"primaryText":{"content":"A Short"}},
            "onTap":{"reelWatchEndpoint":{"videoId":"hhphQ8EyYG0"}},
            "thumbnailViewModel":{"image":{"sources":[{"url":"poster","width":405,"height":720}]}}
        }});
        let mut nested = v.clone();
        let lock = &mut nested["shortsLockupViewModelV2"];
        let image = lock["thumbnailViewModel"].take();
        lock["thumbnailViewModel"] = json!({"thumbnailViewModel":image});
        for data in [v, nested] {
            let feed = parse_home(&data);
            assert_eq!(feed.items[0].thumbs.first().map(|t| t.url.as_str()), Some("poster"));
        }
    }

    #[test]
    fn shorts_use_renderer_signals_not_titles_or_length_alone() {
        let result = parse_home(&json!([
            {"compactVideoRenderer":{"title":{"simpleText":"#shorts"},"videoId":"ordinary","lengthText":{"simpleText":"0:15"}}},
            {"videoRenderer":{"title":{"simpleText":"Short"},"videoId":"badge","thumbnailOverlays":[{"thumbnailOverlayTimeStatusRenderer":{"style":"SHORTS"}}]}},
            {"compactVideoRenderer":{"title":{"simpleText":"Reel"},"videoId":"endpoint","navigationEndpoint":{"reelWatchEndpoint":{}}}}
        ]));
        assert_eq!(result.items.iter().map(|v| v.short).collect::<Vec<_>>(), [false, true, true]);
    }

    #[test]
    fn portrait_short_and_video_rows_stay_in_their_original_positions() {
        let v = json!({"contents": [
            {"videoRenderer":{"videoId":"first","title":{"simpleText":"First"}}},
            {"shortsLockupViewModel":{
                "onTap":{"innertubeCommand":{"reelWatchEndpoint":{"videoId":"reel"}}},
                "thumbnail":{"sources":[{"url":"cover","width":300,"height":450}]},
                "overlayMetadata":{"primaryText":{"content":"Short title"},"secondaryText":{"content":"902 views"}}
            }},
            {"videoRenderer":{"videoId":"last","title":{"simpleText":"Last"}}}
        ]});
        let feed = parse_home(&v);
        assert_eq!(feed.items.iter().map(|v| (v.id.as_str(),v.short)).collect::<Vec<_>>(), [("first",false),("reel",true),("last",false)]);
        assert_eq!(feed.items[1].title, "Short title");
        assert_eq!(feed.items[1].thumbs[0].height, 450);
    }

    #[test]
    fn related_rail_excludes_video_references_inside_the_primary_column() {
        let v = json!({"contents":{"twoColumnWatchNextResultsRenderer":{
            "results":{"results":{"contents":[{"videoRenderer":{"videoId":"credit","title":{"simpleText":"Used in this video"}}}]}},
            "secondaryResults":{"secondaryResults":{"results":[{"compactVideoRenderer":{"videoId":"other","title":{"simpleText":"Related video"}}}]}}
        }}});
        let w = parse_watch(&v, "playing");
        assert_eq!(w.up_next.len(), 1);
        assert_eq!(w.up_next[0].id, "other");
    }

    #[test]
    fn classic_video_renderer_parses_with_byline() {
        let v = json!({"contents": {"richGridRenderer": {"contents": [
            {"richItemRenderer": {"content": {"videoRenderer": {
                "videoId": "aqz-KE-bpKQ",
                "title": {"runs": [{"text": "Big Buck Bunny 4K"}]},
                "thumbnail": {"thumbnails": [{"url": "https://i.ytimg.com/vi/aqz-KE-bpKQ/hqdefault.jpg", "width": 480, "height": 360}]},
                "longBylineText": {"runs": [{"text": "Blender", "navigationEndpoint": {"browseEndpoint": {"browseId": "UC123"}}}]},
                "shortViewCountText": {"simpleText": "1.2M views"},
                "publishedTimeText": {"simpleText": "3 years ago"},
                "lengthText": {"simpleText": "9:56"}
            }}}},
            // The same video again later in the response: kept once.
            {"richItemRenderer": {"content": {"videoRenderer": {
                "videoId": "aqz-KE-bpKQ",
                "title": {"runs": [{"text": "Big Buck Bunny 4K (repeat)"}]}
            }}}}
        ]}}});
        let items = parse_home(&v).items;
        assert_eq!(items.len(), 1);
        let it = &items[0];
        assert_eq!(it.id, "aqz-KE-bpKQ");
        assert_eq!(it.title, "Big Buck Bunny 4K");
        assert_eq!(it.channel.as_deref(), Some("Blender"));
        assert_eq!(it.channel_id.as_deref(), Some("UC123"));
        assert_eq!(it.views.as_deref(), Some("1.2M views"));
        assert_eq!(it.published.as_deref(), Some("3 years ago"));
        assert_eq!(it.duration.as_deref(), Some("9:56"));
        assert_eq!(it.thumbs.len(), 1);
        assert_eq!(it.thumbs[0].width, 480);
    }

    #[test]
    fn lockup_view_model_parses_metadata_rows_and_badge() {
        let v = json!({"contents": {"richGridRenderer": {"contents": [
            {"richItemRenderer": {"content": {"lockupViewModel": {
                "contentId": "dQw4w9WgXcQ",
                "contentType": "VIDEO",
                "contentImage": {"thumbnailViewModel": {
                    "image": {"sources": [{"url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg", "width": 480, "height": 360}]},
                    "overlays": [{"badgeViewModel": {"text": {"content": "3:33"}}}]
                }},
                "metadata": {
                    "title": {"content": "Never Gonna Give You Up"},
                    "metadataRowContainer": {"rows": [
                        {"parts": [{"text": {"content": "Rick Astley"}, "commandRuns": [{"onTap": {"innertubeCommand": {"browseEndpoint": {"browseId": "UCuAXFkgswL7iDzYRjujf7tFS"}}}}]}]},
                        {"parts": [{"text": {"content": "1.6B views"}}, {"text": {"content": " • "}}, {"text": {"content": "15 years ago"}}]}
                    ]}
                }
            }}}}
        ]}}});
        let items = parse_home(&v).items;
        assert_eq!(items.len(), 1);
        let it = &items[0];
        assert_eq!(it.id, "dQw4w9WgXcQ");
        assert_eq!(it.title, "Never Gonna Give You Up");
        assert_eq!(it.channel.as_deref(), Some("Rick Astley"));
        assert_eq!(it.channel_id.as_deref(), Some("UCuAXFkgswL7iDzYRjujf7tFS"));
        assert_eq!(it.views.as_deref(), Some("1.6B views"));
        assert_eq!(it.published.as_deref(), Some("15 years ago"));
        assert_eq!(it.duration.as_deref(), Some("3:33"));
        assert_eq!(it.thumbs.len(), 1);
    }

    #[test]
    fn reel_and_compact_renderers_parse() {
        let v = json!({"contents": [
            {"reelVideoRenderer": {
                "videoId": "rYmRDYC1N1A",
                "headline": {"simpleText": "Ranking The Funniest Cat Moments"},
                "thumbnail": {"thumbnails": [{"url": "https://i.ytimg.com/vi/rYmRDYC1N1A/hqdefault.jpg", "width": 320, "height": 180}]},
                "viewCountText": {"simpleText": "1.2M views"},
                "navigationEndpoint": {"reelWatchEndpoint": {"videoId": "rYmRDYC1N1A"}}
            }},
            {"compactVideoRenderer": {
                "videoId": "t-IfPeYYSBM",
                "title": {"runs": [{"text": "HAHAHAHA Funny Cat Moment #catshorts"}]},
                "thumbnail": {"thumbnails": [{"url": "https://i.ytimg.com/vi/t-IfPeYYSBM/hqdefault.jpg", "width": 320, "height": 180}]},
                "shortBylineText": {"runs": [{"text": "Cats"}]},
                "shortViewCountText": {"simpleText": "840K views"},
                "navigationEndpoint": {"watchEndpoint": {"videoId": "t-IfPeYYSBM"}}
            }}
        ]});
        let items = parse_home(&v).items;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "rYmRDYC1N1A");
        assert!(items[0].short, "a reel is a Short");
        assert_eq!(items[0].views.as_deref(), Some("1.2M views"));
        assert_eq!(items[1].id, "t-IfPeYYSBM");
        assert!(!items[1].short, "a compact from a mixed feed is not marked");
    }

    #[test]
    fn empty_and_shapeless_responses_have_no_videos() {
        assert!(parse_home(&json!({"contents": {}})).items.is_empty());
        assert!(parse_home(&json!({})).items.is_empty());
        assert!(parse_home(&json!({"contents": {"richGridRenderer": {"contents": [{"richItemRenderer": {"content": {"shelfRenderer": {}}}}]}}})).items.is_empty());
    }

    #[test]
    fn signed_out_home_nudge_becomes_the_notice() {
        // The real signed-out FEwhat_to_watch answer (2026-12-12, captured):
        // a feed nudge and no videos at all.
        let v = json!({"contents": {"twoColumnBrowseResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"richGridRenderer": {"contents": [{"richSectionRenderer": {"content": {"feedNudgeRenderer": {
            "title": {"runs": [{"text": "Try searching to get started"}]},
            "subtitle": {"runs": [{"text": "Start watching videos to help us build a feed of videos you'll love."}]}
        }}}}]}}}}]}}});
        let feed = parse_home(&v);
        assert!(feed.items.is_empty());
        assert_eq!(feed.notice.as_deref(), Some("Try searching to get started Start watching videos to help us build a feed of videos you'll love."));
    }

    #[test]
    fn downloads_registry_roundtrips_and_replaces() {
        let dir = std::env::temp_dir().join(format!("youtify-dl-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        record_download(&dir, "aaa111bbb22", "First", std::path::Path::new("C:/dl/first.mp4"), 1080);
        record_download(&dir, "ccc333ddd44", "Second", std::path::Path::new("C:/dl/second.mp4"), 2160);
        record_download(&dir, "aaa111bbb22", "First again", std::path::Path::new("C:/dl/first2.mp4"), 2160);
        let list = downloads_list(&dir);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].title, "Second");
        assert_eq!((list[1].title.as_str(), list[1].height), ("First again", 2160));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watch_page_parses_title_owner_and_up_next_without_the_current_video() {
        // Trimmed from the real signed-out `next` answer for dQw4w9WgXcQ
        // (2026-12-12): the current video also appears as a lockup, and
        // up-next repeats one entry — both must drop out.
        let primary = json!({"videoPrimaryInfoRenderer": {
            "title": {"runs": [{"text": "Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster)"}]},
            "viewCount": {"videoViewCountRenderer": {"viewCount": {"simpleText": "1,845,929,187 views"}}},
            "dateText": {"simpleText": "Oct 25, 2009"}
        }});
        let secondary = json!({"videoSecondaryInfoRenderer": {"owner": {"videoOwnerRenderer": {
            "title": {"runs": [{"text": "Rick Astley"}]},
            "subscriberCountText": {"simpleText": "4.56M subscribers"}
        }}}});
        // Watch-shaped lockups (real `next` nesting, trimmed).
        let current = json!({"richItemRenderer": {"content": {"lockupViewModel": {
            "contentId": "dQw4w9WgXcQ",
            "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
            "metadata": {"lockupMetadataViewModel": {"title": {"content": "Never Gonna Give You Up (Official Video)"}}}
        }}}});
        let next = json!({"richItemRenderer": {"content": {"lockupViewModel": {
            "contentId": "abc123def45",
            "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
            "metadata": {"lockupMetadataViewModel": {
                "title": {"content": "Together Forever (Official Video)"},
                "metadata": {"contentMetadataViewModel": {"metadataRows": [
                    {"metadataParts": [{"text": {"content": "Rick Astley"}}]},
                    {"metadataParts": [{"text": {"content": "48M views"}}, {"text": {"content": " • "}}, {"text": {"content": "38 years ago"}}]}
                ]}}
            }}
        }}}});
        let dup = json!({"richItemRenderer": {"content": {"lockupViewModel": {
            "contentId": "abc123def45",
            "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
            "metadata": {"lockupMetadataViewModel": {"title": {"content": "Together Forever (Official Video)"}}}
        }}}});
        let v = json!({"contents": {"twoColumnWatchNextResults": {
            "results": {"results": {"contents": [primary, secondary]}},
            "secondaryResults": {"secondaryResults": {"results": {"contents": [current, next, dup]}}}
        }}});
        let w = parse_watch(&v, "dQw4w9WgXcQ");
        assert_eq!(w.title, "Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster)");
        assert_eq!(w.views.as_deref(), Some("1,845,929,187 views"));
        assert_eq!(w.published.as_deref(), Some("Oct 25, 2009"));
        assert_eq!(w.channel.as_deref(), Some("Rick Astley"));
        assert_eq!(w.subscribers.as_deref(), Some("4.56M subscribers"));
        assert_eq!(w.up_next.len(), 1);
        assert_eq!(w.up_next[0].id, "abc123def45");
        assert_eq!(w.up_next[0].views.as_deref(), Some("48M views"));
    }

    /// Live: signed-out watch answers with a title and up-next videos.
    /// `cargo test --locked yt::tests::live_watch -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_watch_answers_with_title_and_up_next() {
        let dir = std::env::temp_dir().join("youtify-yt-live-test");
        std::fs::create_dir_all(&dir).unwrap();
        let api = Api::new(&dir);
        let w = watch(&api, "dQw4w9WgXcQ", false).await.unwrap();
        assert!(w.title.contains("Never Gonna Give You Up"), "title: {}", w.title);
        assert!(!w.up_next.is_empty(), "no up-next videos");
        assert!(w.up_next.iter().all(|v| v.id != "dQw4w9WgXcQ"), "current video leaked into up-next");
    }

    /// Live: signed-out search answers with videos (home does not, above).
    /// `cargo test --locked yt::tests::live_search -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_search_answers_with_videos() {
        let dir = std::env::temp_dir().join("youtify-yt-live-test");
        std::fs::create_dir_all(&dir).unwrap();
        let api = Api::new(&dir);
        let feed = search(&api, "lofi beats", false).await.unwrap();
        assert!(!feed.items.is_empty(), "signed-out search returned no videos");
        assert!(!feed.items[0].title.is_empty());
        assert!(feed.items[0].channel.is_some(), "first hit has no channel: {:?}", feed.items[0]);
    }
}
