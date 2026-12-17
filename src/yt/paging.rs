//! Route-specific continuation tokens. Never consume a nested shelf's cursor
//! as a whole page, or a comment cursor as related videos.
use super::{Api, HomeFeed, SearchQuery, VideoItem, discovery, parse_home};
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub enum More {
    Browse(String),
    Subscriptions(String),
    Search(String),
    Related(String),
    Public(u8),
    PublicTopic(String),
    Uploads(Vec<String>),
}

/// Horizontal paging is independent of the vertical feed's continuation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShortPager {
    pub next: Option<SearchQuery>,
    misses: u8,
    // Only general discovery may fall back to other public topics.
    public_topics: Option<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct ShelfRequest {
    pub query: SearchQuery,
    pub public: bool,
    /// First ID in the shelf. None seeds an empty shelf or extends the reel.
    pub anchor: Option<String>,
}

#[derive(Debug, Default)]
pub struct ShortBatch {
    pub items: Vec<VideoItem>,
    pub next: Option<SearchQuery>,
    pub anchor: Option<String>,
}

impl discovery::SearchPage {
    pub fn shorts_filter(&self) -> Option<SearchQuery> {
        self.chips
            .iter()
            .chain(self.groups.iter().flat_map(|g| &g.1))
            .find(|it| !it.selected && it.label.eq_ignore_ascii_case("Shorts"))
            .map(|choice| choice.target.clone())
    }
}

impl ShelfRequest {
    pub async fn load(self, api: &Api, auth: bool) -> anyhow::Result<ShortBatch> {
        let auth = auth && !self.public;
        let mut q = self.query;
        let first = q.chip.is_none() && q.params.is_none();
        let mut page = q.load(api, auth).await?;
        if first
            && let Some(filter) = page.shorts_filter()
            && let Ok(filtered) = filter.load(api, auth).await
            && filtered.feed.items.iter().any(|v| v.short)
        {
            q = filter;
            page = filtered;
        }
        let mut items = page.feed.items;
        items.retain(|v| v.short);
        if first && items.is_empty() && page.feed.next.is_none() {
            items = super::shorts(api, &q.text, auth).await?;
        }
        let next = page
            .feed
            .next
            .filter(|t| Some(t) != q.chip.as_ref())
            .map(|token| SearchQuery {
                chip: Some(token),
                ..q
            });
        Ok(ShortBatch {
            items,
            next,
            anchor: self.anchor,
        })
    }
}

impl ShortPager {
    pub fn new(query: SearchQuery) -> Self {
        Self {
            next: Some(query),
            ..Default::default()
        }
    }

    pub fn home() -> Self {
        Self {
            public_topics: Some((
                getrandom::u32().unwrap_or_default() as usize % discovery::TOPICS.len(),
                0,
            )),
            ..Self::new("#shorts".into())
        }
    }

    pub fn request(&self, anchor: Option<String>) -> Option<ShelfRequest> {
        Some(ShelfRequest {
            query: self.next.clone()?,
            public: self.public_topics.is_some(),
            anchor,
        })
    }

    pub fn extend(&mut self, items: &mut Vec<VideoItem>, batch: ShortBatch) {
        let mut ids: std::collections::HashSet<_> = items.iter().map(|v| v.id.clone()).collect();
        let fresh: Vec<_> = batch
            .items
            .into_iter()
            .filter(|v| v.short && ids.insert(v.id.clone()))
            .collect();
        log::debug!(
            "Shorts page: {} added, continuation={}",
            fresh.len(),
            batch.next.is_some()
        );
        self.misses = if fresh.is_empty() { self.misses + 1 } else { 0 };
        self.next = batch
            .next
            .filter(|q| self.misses < 3 && Some(q) != self.next.as_ref());
        if self.next.is_none()
            && self.misses < 3
            && let Some((start, used)) = &mut self.public_topics
            && *used < discovery::TOPICS.len()
        {
            // A #shorts response can end without a cursor. Use the same
            // bounded, anonymous topic set as public Home, once each.
            let topic = discovery::TOPICS[(*start + *used) % discovery::TOPICS.len()];
            *used += 1;
            self.next = Some(SearchQuery::from(format!("{topic} #shorts").as_str()));
        }
        let at = if let Some(anchor) = batch.anchor {
            let Some(first) = items.iter().position(|v| v.short && v.id == anchor) else {
                return;
            };
            first + items[first..].iter().take_while(|v| v.short).count()
        } else if items.iter().all(|v| v.short) {
            items.len()
        } else {
            items.len().min(3)
        };
        items.splice(at..at, fresh);
    }
}

fn cursor(node: &Value) -> Option<String> {
    let mut queue = std::collections::VecDeque::from([node]);
    while let Some(n) = queue.pop_front() {
        if let Some(s) = n
            .pointer("/continuationItemRenderer/continuationEndpoint/continuationCommand/token")
            .or_else(|| n.pointer("/continuations/0/nextContinuationData/continuation"))
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
        {
            return Some(s.into());
        }
        match n {
            Value::Object(o) => {
                for (key, child) in o {
                    if !matches!(
                        key.as_str(),
                        "richShelfRenderer"
                            | "reelShelfRenderer"
                            | "shelfRenderer"
                            | "menuRenderer"
                            | "adSlotRenderer"
                            | "videoRenderer"
                            | "lockupViewModel"
                            | "chipCloudRenderer"
                            | "commentsEntryPointHeaderRenderer"
                    ) {
                        queue.push_back(child);
                    }
                }
            }
            Value::Array(a) => queue.extend(a),
            _ => {}
        }
    }
    None
}

pub(super) fn browse(data: &Value) -> HomeFeed {
    let root = data.get("contents").unwrap_or(data);
    let tab = root
        .pointer("/twoColumnBrowseResultsRenderer/tabs")
        .or_else(|| root.pointer("/singleColumnBrowseResultsRenderer/tabs"))
        .and_then(Value::as_array)
        .and_then(|tabs| tabs.iter().find(|v| v["tabRenderer"]["selected"] == true))
        .and_then(|v| v.pointer("/tabRenderer/content"));
    let scope = tab.unwrap_or(root);
    let mut feed = parse_home(scope);
    feed.next = cursor(scope);
    feed
}

pub async fn load_more(api: &Api, more: More, auth: bool) -> anyhow::Result<HomeFeed> {
    let (endpoint, token) = match more {
        More::Uploads(channels) => return super::subscriptions::batch(api, channels).await,
        More::Subscriptions(token) => {
            let page = api.call_youtube_signed_in("browse", json!({"continuation": token})).await?;
            return Ok(browse(&page));
        }
        More::Search(s) => return discovery::more(api, &s, auth).await,
        More::PublicTopic(token) => return discovery::more(api, &token, false).await,
        More::Public(seed) => return Ok(discovery::public_page(api, seed).await),
        More::Browse(s) => ("browse", s),
        More::Related(s) => ("next", s),
    };
    let page = api
        .call_youtube(endpoint, json!({"continuation":token}), auth)
        .await?;
    Ok(browse(&page))
}

impl HomeFeed {
    // Only regroup Home. Search, channels and playlists keep the server order.
    pub fn arrange_home(&mut self, previous: &[String]) {
        let (mut videos, shorts): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|v| !v.short);
        if !previous.is_empty() {
            videos.sort_by_key(|v| previous.contains(&v.id));
            if videos.len() > 1 && previous.first() == videos.first().map(|v| &v.id) {
                videos.rotate_left(1);
            }
        }
        let mut shorts = shorts.into_iter().peekable();
        for (i, v) in videos.into_iter().enumerate() {
            self.items.push(v);
            if i % 12 == 5 && shorts.peek().is_some() {
                // Preserve a useful tail instead of splitting 12 cards into
                // two six-card rows with just one extra card at desktop width.
                let count = if shorts.len() >= 24 { 15 } else { shorts.len() };
                self.items.extend(shorts.by_ref().take(count));
            }
        }
        self.items.extend(shorts);
    }

    pub fn more_home(&mut self, mut page: Self) {
        let ids: std::collections::HashSet<_> = self.items.iter().map(|v| &v.id).collect();
        page.items.retain(|v| !ids.contains(&v.id));
        page.arrange_home(&[]);
        self.discover |= page.discover;
        self.append(page);
    }

    pub fn following(&self) -> Option<More> {
        if let Some(t) = &self.next {
            return Some(if self.public_topic {
                More::PublicTopic(t.clone())
            } else if self.subscription_feed {
                More::Subscriptions(t.clone())
            } else {
                More::Browse(t.clone())
            });
        }
        if let Some(ids) = &self.subscribed_channels
            && !ids.is_empty()
        {
            return Some(More::Uploads(ids.clone()));
        }
        // High bits track how many of the four topic groups have been shown.
        self.mix_offset
            .filter(|s| *s < 36)
            .map(|s| More::Public((s + 1) % 12 + (s / 12 + 1) * 12))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_paging_keeps_rows_and_waits_for_input_after_no_progress() {
        let video = VideoItem { id: "seen".into(), ..Default::default() };
        let mut feed = HomeFeed {
            subscription_feed: true,
            items: vec![video.clone()],
            next: Some("first".into()),
            ..Default::default()
        };
        assert!(matches!(feed.following(), Some(More::Subscriptions(cursor)) if cursor == "first"));
        feed.append(HomeFeed { items: vec![video], next: Some("second".into()), ..Default::default() });
        assert!(feed.manual_more);
        assert!(!feed.failed_more);
        assert_eq!(feed.items.len(), 1);
        assert!(matches!(feed.following(), Some(More::Subscriptions(cursor)) if cursor == "second"));
        feed.append(HomeFeed { next: Some("second".into()), ..Default::default() });
        assert!(feed.following().is_none());
        feed.append(HomeFeed { subscribed_channels: Some(vec!["remaining".into()]), ..Default::default() });
        assert!(feed.manual_more);
        assert!(matches!(feed.following(), Some(More::Uploads(ids)) if ids == ["remaining"]));
        assert_eq!(feed.items.len(), 1);
    }
    #[test]
    fn signed_in_home_starts_with_rows_and_repeats_shelves() {
        let mut feed = HomeFeed::default();
        for n in 0..54 {
            feed.items.push(VideoItem {
                id: n.to_string(),
                short: (1..=30).contains(&n),
                ..Default::default()
            });
        }
        feed.arrange_home(&["0".into()]);
        assert_ne!(feed.items[0].id, "0");
        assert!(feed.items[..6].iter().all(|v| !v.short));
        assert!(feed.items[6..21].iter().all(|v| v.short));
        assert!(feed.items[21..33].iter().all(|v| !v.short));
        assert!(feed.items[33..48].iter().all(|v| v.short));
        assert_eq!(feed.items.len(), 54);
    }

    fn cont(name: &str) -> Value {
        json!({"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":name}}}})
    }
    #[test]
    fn selects_active_tab_and_page_cursor_outside_short_shelves() {
        let v = json!({"contents":{"twoColumnBrowseResultsRenderer":{"tabs":[
            {"tabRenderer":{"content":{"contents":[cont("wrong")]}}},
            {"tabRenderer":{"selected":true,"content":{"richGridRenderer":{"contents":[
                {"richShelfRenderer":{"contents":[cont("shelf")]}},
                {"videoRenderer":{"videoId":"A","title":{"simpleText":"Example"}}},cont("right")
            ]}}}}
        ]}}});
        let page = browse(&v);
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.next.as_deref(), Some("right"));
    }
    #[test]
    fn server_chosen_shorts_never_relabel_regular_search_results() {
        let mut f = HomeFeed::default();
        let video = |id: &str, short| VideoItem {
            id: id.into(),
            short,
            ..Default::default()
        };
        f.items = vec![
            video("1", false),
            video("2", false),
            video("3", false),
            video("4", false),
        ];
        f.shelf.extend(
            &mut f.items,
            ShortBatch {
                items: vec![
                    video("1", true),
                    video("unrelated", false),
                    video("s", true),
                ],
                ..Default::default()
            },
        );
        assert_eq!(
            f.items.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(),
            ["1", "2", "3", "s", "4"]
        );
    }
    #[test]
    fn extending_one_row_preserves_other_rows_and_stops_on_a_repeated_cursor() {
        let item = |id: &str, short| VideoItem {
            id: id.to_owned(),
            short,
            ..Default::default()
        };
        let mut feed = vec![item("a", true), item("b", false), item("c", true)];
        let mut pager = ShortPager::new("#shorts".into());
        for i in 0..2 {
            pager.extend(
                &mut feed,
                ShortBatch {
                    items: vec![
                        item("ordinary", false),
                        item("c", true),
                        item("d", true),
                        item("d", true),
                    ],
                    anchor: Some("a".into()),
                    next: Some("next".into()),
                },
            );
            assert_eq!(pager.next.is_some(), i == 0);
        }
        assert_eq!(
            feed.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(),
            ["a", "d", "b", "c"]
        );
    }

    #[test]
    fn only_general_shorts_can_continue_with_public_topics() {
        let mut search = ShortPager::new("piano".into());
        let mut home = ShortPager::home();
        let mut items = Vec::new();
        search.extend(&mut items, ShortBatch::default());
        assert!(search.request(None).is_none());
        home.extend(&mut items, ShortBatch::default());
        let next = home.request(None).unwrap();
        assert!(next.public && next.query.text.ends_with(" #shorts"));
        home.extend(&mut items, ShortBatch::default());
        home.extend(&mut items, ShortBatch::default());
        assert!(home.request(None).is_none(), "stop after empty pages");
    }

    #[test]
    fn public_batches_stop_after_four_unique_topic_groups() {
        let mut f = HomeFeed {
            mix_offset: Some(11),
            ..Default::default()
        };
        let mut offsets = vec![11];
        while let Some(More::Public(seed)) = f.following() {
            offsets.push(seed % 12);
            f.mix_offset = Some(seed);
        }
        assert_eq!(offsets, [11, 0, 1, 2]);
    }
}
