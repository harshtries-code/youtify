//! Public discovery, search refinements and continuation pages.
use super::{Api, HomeFeed, VideoItem, find_first, parse_home, text_of};
use serde_json::{Value, json};
use std::collections::HashSet;

/// An empty new profile can get only a search prompt from YouTube.
/// Use varied *public* results in that case. Do not submit a viewer's
/// history or use their account for these background searches.
pub(super) async fn discover(api: &Api, original: HomeFeed) -> anyhow::Result<HomeFeed> {
    let offset = (getrandom::u32().unwrap_or_default() % 12) as u8;
    let mut feed = original;
    let public = public_page(api, offset).await;
    if !public.items.is_empty() {
        let next = feed.next.take();
        feed.discover = true;
        feed.notice = None;
        feed.append(public);
        feed.next = next;
    }
    Ok(feed)
}

pub(super) const TOPICS: &[&str] = &[
    "science documentaries",
    "gaming highlights",
    "travel films",
    "live music performances",
    "tech reviews",
    "street food",
    "wildlife documentaries",
    "sports highlights",
    "cinematic short films",
    "art and design",
    "space exploration",
    "comedy sketches",
];

pub(super) async fn public_page(api: &Api, seed: u8) -> HomeFeed {
    let offset = usize::from(seed) % TOPICS.len();
    let topic = |i: usize| TOPICS[(offset + i) % TOPICS.len()];
    let videos = |q| async move {
        super::search(api, q, false)
            .await
            .map(|feed| feed.items)
            .unwrap_or_default()
    };
    let short_query = if seed < 12 {
        "#shorts".to_owned()
    } else {
        format!("{} #shorts", topic(0))
    };
    let (a, b, c, shorts) = tokio::join!(
        videos(topic(0)),
        videos(topic(4)),
        videos(topic(8)),
        super::shorts(api, &short_query, false)
    );
    let mut feed = mix(vec![a, b, c, shorts.unwrap_or_default()]);
    feed.mix_offset = Some(seed);
    feed
}

fn mix(groups: Vec<Vec<VideoItem>>) -> HomeFeed {
    let mut seen = HashSet::new();
    let mut videos = Vec::new();
    let mut shorts = Vec::new();
    let mut sources: Vec<_> = groups.into_iter().map(Vec::into_iter).collect();
    loop {
        let mut done = true;
        for it in sources.iter_mut().filter_map(Iterator::next) {
            done = false;
            if seen.insert(it.id.clone()) {
                if it.short {
                    shorts.push(it);
                } else {
                    videos.push(it);
                }
            }
        }
        if done {
            break;
        }
    }
    // Leave room for at least one video below a shelf if a source failed.
    let after = videos.len().saturating_sub(1).min(6);
    videos.splice(after..after, shorts);
    HomeFeed {
        items: videos,
        discover: true,
        ..Default::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SearchQuery {
    pub text: String,
    pub params: Option<String>,
    pub chip: Option<String>,
}

impl From<&str> for SearchQuery {
    fn from(text: &str) -> Self {
        Self {
            text: text.into(),
            ..Default::default()
        }
    }
}

impl SearchQuery {
    fn from_endpoint(endpoint: &Value) -> Option<Self> {
        Some(Self {
            text: endpoint["query"].as_str()?.to_owned(),
            params: endpoint["params"].as_str().map(str::to_owned),
            chip: None,
        })
    }

    pub async fn load(&self, api: &Api, auth: bool) -> anyhow::Result<SearchPage> {
        let mut body = json!({"query": self.text});
        if let Some(params) = &self.params {
            body["params"] = json!(params);
        }
        if let Some(token) = &self.chip {
            body = json!({"continuation":token});
        }
        let data = api.call_youtube("search", body, auth).await?;
        Ok(SearchPage::parse(&data, self.clone()))
    }
}

#[derive(Debug, Clone)]
pub struct Refinement {
    pub label: String,
    pub target: SearchQuery,
    pub selected: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SearchPage {
    pub query: SearchQuery,
    pub feed: HomeFeed,
    pub chips: Vec<Refinement>,
    pub groups: Vec<(String, Vec<Refinement>)>,
    pub correction: Option<(String, SearchQuery)>,
    pub did_you_mean: Option<SearchQuery>,
    pub broad: bool,
    pub channels: Vec<(String, String)>,
    pub lists: Vec<(String, String)>,
    pub failed_more: bool,
}

fn visit(node: &Value, key: &str, f: &mut impl FnMut(&Value)) {
    if let Some(map) = node.as_object() {
        for (k, v) in map {
            if k == key {
                f(v);
            } else {
                visit(v, key, f);
            }
        }
    } else if let Some(array) = node.as_array() {
        for v in array {
            visit(v, key, f);
        }
    }
}

fn results(v: &Value) -> &Value {
    if let Some(items) = v.pointer(
        "/contents/twoColumnSearchResultsRenderer/primaryContents/sectionListRenderer/contents",
    ) {
        return items;
    }
    for key in [
        "onResponseReceivedCommands",
        "onResponseReceivedActions",
        "onResponseReceivedEndpoints",
    ] {
        if let Some(actions) = v[key].as_array() {
            for a in actions {
                for kind in [
                    "appendContinuationItemsAction",
                    "reloadContinuationItemsCommand",
                ] {
                    let items = &a[kind]["continuationItems"];
                    if items.as_array().is_some_and(|list| {
                        list.iter().any(|x| {
                            x.get("itemSectionRenderer").is_some()
                                || x.get("continuationItemRenderer").is_some()
                        })
                    }) {
                        return items;
                    }
                }
            }
        }
    }
    v
}

fn result_feed(v: &Value) -> HomeFeed {
    let list = results(v);
    let mut feed = parse_home(list);
    feed.next = list
        .as_array()
        .and_then(|a| {
            a.iter().rev().find_map(|v| {
                v.pointer(
                    "/continuationItemRenderer/continuationEndpoint/continuationCommand/token",
                )?
                .as_str()
            })
        })
        .map(str::to_owned);
    feed
}

pub async fn more(api: &Api, token: &str, auth: bool) -> anyhow::Result<HomeFeed> {
    let data = api
        .call_youtube("search", json!({"continuation":token}), auth)
        .await?;
    Ok(result_feed(&data))
}

impl HomeFeed {
    pub fn append(&mut self, mut page: Self) {
        let mut seen: HashSet<_> = self.items.iter().map(|it| it.id.clone()).collect();
        page.items.retain(|it| seen.insert(it.id.clone()));
        self.next = page.next.filter(|next| self.next.as_ref() != Some(next));
        // Do not lose a usable next-page token on a duplicate-only batch.
        let stalled = page.items.is_empty() && self.next.is_some();
        if let Some(seed) = page.mix_offset {
            self.mix_offset = Some(seed);
        }
        self.subscribed_channels = page.subscribed_channels;
        self.manual_more = self.subscription_feed && page.items.is_empty() && self.following().is_some();
        self.failed_more = page.failed_more || (stalled && !self.subscription_feed);
        self.items.extend(page.items);
    }
}

impl SearchPage {
    fn parse(v: &Value, query: SearchQuery) -> Self {
        let list = results(v);
        let mut page = Self {
            feed: result_feed(v),
            query,
            ..Default::default()
        };
        super::playlists(list, &mut page.lists);
        visit(list, "channelRenderer", &mut |r| {
            if let (Some(id), Some(name)) = (r["channelId"].as_str(), text_of(&r["title"])) {
                page.channels.push((id.into(), name));
            }
        });
        page.correction = find_first(list, "showingResultsForRenderer").and_then(|r| {
            Some((
                text_of(&r["correctedQuery"])?,
                SearchQuery::from_endpoint(&r["originalQueryEndpoint"]["searchEndpoint"])?,
            ))
        });
        page.did_you_mean = find_first(list, "didYouMeanRenderer").and_then(|r| {
            SearchQuery::from_endpoint(&r["correctedQueryEndpoint"]["searchEndpoint"])
                .or_else(|| text_of(&r["correctedQuery"]).map(|q| q.as_str().into()))
        });
        page.broad = page.only_broad_matches();
        visit(v, "chipCloudChipRenderer", &mut |r| {
            let Some(label) = text_of(&r["text"]) else {
                return;
            };
            let selected = r["isSelected"] == true;
            let chip = r
                .pointer("/navigationEndpoint/continuationCommand/token")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if (!selected && chip.is_none()) || page.chips.iter().any(|c| c.label == label) {
                return;
            }
            let target = SearchQuery {
                chip,
                ..page.query.clone()
            };
            page.chips.push(Refinement {
                label,
                target,
                selected,
            });
        });
        visit(v, "searchFilterGroupRenderer", &mut |g| {
            let Some(title) = text_of(&g["title"]) else {
                return;
            };
            let filters: Vec<_> = g["filters"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| {
                    let r = &f["searchFilterRenderer"];
                    let label = text_of(&r["label"])?;
                    let target =
                        SearchQuery::from_endpoint(&r["navigationEndpoint"]["searchEndpoint"])?;
                    Some(Refinement {
                        label,
                        target,
                        selected: r["status"] == "FILTER_STATUS_SELECTED",
                    })
                })
                .collect();
            if !filters.is_empty() {
                page.groups.push((title, filters));
            }
        });
        page
    }

    // Some nonsense queries still return a few ordinary, unrelated video renderers
    // and a cursor. Keep them accessible without presenting them as exact hits.
    fn only_broad_matches(&self) -> bool {
        if self.correction.is_some()
            || self.query.chip.is_some()
            || self.query.params.is_some()
            || (self.feed.items.is_empty() && self.channels.is_empty() && self.lists.is_empty())
        {
            return false;
        }
        let query = self.query.text.to_lowercase();
        let words: Vec<_> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 3)
            .collect();
        if words.is_empty()
            || (self.did_you_mean.is_none()
                && (words.len() != 1 || words[0].chars().count() < 7 || self.feed.items.len() > 6))
        {
            return false;
        }
        let matches = |s: &str| {
            let s = s.to_lowercase();
            words.iter().any(|word| s.contains(word))
        };
        !self
            .channels
            .iter()
            .chain(&self.lists)
            .any(|(_, name)| matches(name))
            && !self.feed.items.iter().any(|v| {
                matches(&v.title)
                    || v.channel.as_deref().is_some_and(matches)
                    || v.summary.as_deref().is_some_and(matches)
                    || v.id.to_lowercase() == query
            })
    }

    pub fn inherit_controls(&mut self, previous: &Self) {
        if self.query.chip.is_none()
            || self.query.text != previous.query.text
            || self.query.params != previous.query.params
        {
            return;
        }
        if self.groups.is_empty() {
            self.groups.clone_from(&previous.groups);
        }
        if self.chips.is_empty() {
            self.chips.clone_from(&previous.chips);
            for chip in &mut self.chips {
                chip.selected = chip.target == self.query;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, short: bool) -> VideoItem {
        VideoItem {
            id: id.into(),
            short,
            ..Default::default()
        }
    }

    #[test]
    fn spelling_suggestion_and_unrelated_fallback_do_not_impersonate_a_match() {
        let data = json!([{"didYouMeanRenderer":{"correctedQuery":{"runs":[{"text":"youtify"}]},
            "correctedQueryEndpoint":{"searchEndpoint":{"query":"youtify","params":"literal"}}}},
            {"videoRenderer":{"videoId":"nature","title":{"simpleText":"Mountain streams"}}}]);
        let page = SearchPage::parse(&data, "uituyifuy".into());
        assert!(page.broad);
        assert_eq!(
            page.did_you_mean.unwrap().params.as_deref(),
            Some("literal")
        );
        assert_eq!(page.feed.items.len(), 1);
        assert!(!SearchPage::parse(&data, "mountain".into()).broad);
        assert!(SearchPage::parse(&data[1], "jxkuwqzxv".into()).broad);
        assert!(!SearchPage::parse(&data[1], "chill mix".into()).broad);
    }

    #[test]
    fn discovery_mixes_sources_without_repeats_or_relabeling_uploads() {
        let feed = mix(vec![
            vec![
                item("1", false),
                item("3", false),
                item("5", false),
                item("6", false),
            ],
            vec![
                item("2", false),
                item("4", false),
                item("5", false),
                item("7", false),
            ],
            vec![item("s", true), item("1", false), item("s", true)],
        ]);
        assert!(feed.discover);
        assert_eq!(
            feed.items.iter().map(|v| &v.id).collect::<Vec<_>>(),
            ["1", "2", "3", "4", "5", "6", "s", "7"]
        );
        assert_eq!(feed.items.iter().filter(|v| v.short).count(), 1);
        assert!(!mix(vec![vec![item("1", false)]]).items[0].short);
    }

    #[test]
    fn search_keeps_literal_correction_and_scopes_the_next_page() {
        let data = json!({"contents":{"twoColumnSearchResultsRenderer":{"primaryContents":{"sectionListRenderer":{"contents":[
            {"showingResultsForRenderer":{"correctedQuery":{"runs":[{"text":"some "},{"text":"music"}]},
              "originalQueryEndpoint":{"searchEndpoint":{"query":"soem music","params":"exact"}}}},
            {"itemSectionRenderer":{"contents":[{"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"shelf"}}}}]}},
            {"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"page"}}}}
        ]}}}},"chips":[{"chipCloudChipRenderer":{"text":{"simpleText":"Live"},"navigationEndpoint":{"continuationCommand":{"token":"live"}}}}]});
        let page = SearchPage::parse(&data, SearchQuery::from("soem music"));
        assert_eq!(page.feed.next.as_deref(), Some("page"));
        let (corrected, literal) = page.correction.unwrap();
        assert_eq!(corrected, "some music");
        assert_eq!(literal.params.as_deref(), Some("exact"));
        assert_eq!(page.chips[0].target.chip.as_deref(), Some("live"));
    }

    #[test]
    fn paging_keeps_cards_on_duplicate_or_repeated_cursor() {
        let mut page = HomeFeed {
            items: vec![item("a", false)],
            next: Some("token".into()),
            ..Default::default()
        };
        page.append(HomeFeed {
            items: vec![item("a", false), item("b", true)],
            next: Some("token".into()),
            ..Default::default()
        });
        assert_eq!(page.items.len(), 2);
        assert!(page.next.is_none());
    }
}
