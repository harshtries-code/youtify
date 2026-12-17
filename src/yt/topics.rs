//! Home filter bar. Keep server tokens tied to their own endpoint.
use super::{Api, HomeFeed, SearchQuery, find_first, paging, text_of};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Topic {
    Continuation(String),
    Browse(String),
    Public(String),
}

pub(super) fn parse(data: &Value) -> Vec<(String, Topic)> {
    let Some(bar) = find_first(data, "feedFilterChipBarRenderer")
        .or_else(|| find_first(data, "chipCloudRenderer"))
    else {
        return Vec::new();
    };
    let mut topics = Vec::new();
    for item in bar["contents"]
        .as_array()
        .or_else(|| bar["chips"].as_array())
        .into_iter()
        .flatten()
    {
        let r = &item["chipCloudChipRenderer"];
        let Some(label) = text_of(&r["text"]) else {
            continue;
        };
        if r["isSelected"] == true || topics.iter().any(|(l, _)| l == &label) {
            continue;
        }
        let ep = &r["navigationEndpoint"];
        let target = if let Some(token) = ep["continuationCommand"]["token"].as_str() {
            Topic::Continuation(token.into())
        } else if ep["browseEndpoint"]["browseId"] == "FEwhat_to_watch"
            && let Some(params) = ep["browseEndpoint"]["params"].as_str()
        {
            Topic::Browse(params.into())
        } else {
            continue;
        };
        topics.push((label, target));
    }
    topics
}

pub fn defaults() -> Vec<(String, Topic)> {
    [
        (crate::tr!("yt-topic-music"), "music performances"),
        (crate::tr!("yt-topic-gaming"), "gaming highlights"),
        (crate::tr!("yt-topic-tech"), "technology reviews"),
        (crate::tr!("yt-topic-films"), "movie trailers"),
        (crate::tr!("yt-topic-science"), "science documentaries"),
        (crate::tr!("yt-topic-news"), "latest news"),
        (crate::tr!("yt-topic-food"), "cooking recipes"),
        (crate::tr!("yt-topic-sport"), "sports highlights"),
        (crate::tr!("yt-topic-travel"), "travel films"),
        (crate::tr!("yt-topic-art"), "art and design"),
        (crate::tr!("yt-topic-comedy"), "comedy sketches"),
        (crate::tr!("yt-topic-nature"), "wildlife documentaries"),
    ]
    .into_iter()
    .map(|(label, q)| (label.to_owned(), Topic::Public(q.into())))
    .collect()
}

impl Topic {
    pub async fn load(self, api: &Api, auth: bool) -> anyhow::Result<HomeFeed> {
        let body = match self {
            Self::Public(q) => {
                let mut feed = SearchQuery::from(q.as_str()).load(api, false).await?.feed;
                feed.public_topic = true;
                return Ok(feed);
            }
            Self::Continuation(token) => json!({"continuation":token}),
            Self::Browse(params) => json!({"browseId":"FEwhat_to_watch","params":params}),
        };
        Ok(paging::browse(
            &api.call_youtube("browse", body, auth).await?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skips_selected_and_unsupported_topics_and_uses_public_paging_only_for_public_search() {
        let data = json!({"feedFilterChipBarRenderer":{"contents":[
            {"chipCloudChipRenderer":{"text":"All","isSelected":true}},
            {"chipCloudChipRenderer":{"text":"Create","navigationEndpoint":{}}},
            {"chipCloudChipRenderer":{"text":"Gaming","navigationEndpoint":{"continuationCommand":{"token":"next"}}}}
        ]}});
        assert_eq!(
            parse(&data),
            [("Gaming".into(), Topic::Continuation("next".into()))]
        );
        let f = HomeFeed {
            public_topic: true,
            next: Some("q".into()),
            ..Default::default()
        };
        assert!(matches!(
            f.following(),
            Some(super::super::More::PublicTopic(_))
        ));
    }
}
