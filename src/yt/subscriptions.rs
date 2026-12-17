//! Secondary source when the account's subscriptions grid is empty.
//! Only take uploads from channels listed by the account, never recommendations.
use super::{Api, HomeFeed, VideoItem, find_first};
use serde_json::{Value, json};

fn channels(value: &Value, ids: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, node) in map {
                match key.as_str() {
                    "channelRenderer" | "gridChannelRenderer" => {
                        if find_first(node, "subscribed") != Some(&Value::Bool(false)) {
                            push_valid_channel_id(ids, node["channelId"].as_str());
                        }
                    }
                    "lockupViewModel"
                        if node["contentType"]
                            .as_str()
                            .is_some_and(|v| v.ends_with("CHANNEL")) =>
                    {
                        if find_first(node, "subscribed") != Some(&Value::Bool(false)) {
                            push_valid_channel_id(ids, node["contentId"].as_str());
                        }
                    }
                    "shelfRenderer" => {
                        for kind in ["expandedShelfContentsRenderer", "expandableShelfRenderer"] {
                            if let Some(items) = node
                                .get("content")
                                .and_then(|content| content.get(kind))
                                .and_then(|shelf| shelf.get("items"))
                                .and_then(Value::as_array)
                            {
                                channels_from_shelf_items(items, ids);
                            }
                        }
                    }
                    "expandedShelfContentsRenderer" | "expandableShelfRenderer" => {
                        if let Some(items) = node.get("items").and_then(Value::as_array) {
                            channels_from_shelf_items(items, ids);
                        }
                    }
                    "richShelfRenderer" | "adSlotRenderer" | "videoRenderer" => {}
                    _ => channels(node, ids),
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                channels(item, ids);
            }
        }
        _ => {}
    }
}

fn push_valid_channel_id(ids: &mut Vec<String>, id: Option<&str>) {
    if let Some(id) = id
        && id.len() == 24
        && id.starts_with("UC")
        && id.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        && !ids.iter().any(|v| v == id)
    {
        ids.push(id.to_owned());
    }
}

fn channels_from_shelf_items(items: &[Value], ids: &mut Vec<String>) {
    for item in items {
        let Some(item) = item.as_object() else {
            continue;
        };
        let Some(node) = item
            .get("channelRenderer")
            .or_else(|| item.get("gridChannelRenderer"))
        else {
            continue;
        };
        if node
            .get("subscribeButton")
            .and_then(|button| button.get("subscribeButtonRenderer"))
            .and_then(|renderer| renderer.get("subscribed"))
            == Some(&Value::Bool(true))
        {
            push_valid_channel_id(ids, node.get("channelId").and_then(Value::as_str));
        }
    }
}

fn upload_scope(value: &Value) -> Option<&Value> {
    let root = value.get("contents").unwrap_or(value);
    let tabs = root
        .pointer("/twoColumnBrowseResultsRenderer/tabs")
        .or_else(|| root.pointer("/singleColumnBrowseResultsRenderer/tabs"));
    match tabs {
        Some(tabs) => tabs.as_array()?.iter()
            .map(|tab| &tab["tabRenderer"])
            .find(|tab| tab["selected"] == true)?
            .get("content"),
        None => Some(root),
    }
}

// The modern uploads playlist can wrap its grid in an item section.
fn upload_containers(scope: &Value) -> impl Iterator<Item = &Value> {
    let nested = scope.pointer("/sectionListRenderer/contents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|section| section.pointer("/itemSectionRenderer/contents")?.as_array())
        .flatten();
    std::iter::once(scope).chain(nested)
}

fn uploads(value: &Value, id: &str) -> Option<Vec<VideoItem>> {
    let playlist = format!("UU{}", id.strip_prefix("UC")?);
    let scope = upload_scope(value)?;
    let identity = [
        (value.pointer("/metadata/channelMetadataRenderer/externalId"), id),
        (value.pointer("/metadata/playlistMetadataRenderer/playlistId"), playlist.as_str()),
        (value.pointer("/header/playlistHeaderRenderer/playlistId"), playlist.as_str()),
    ];
    if identity.iter().any(|(field, expected)| {
        field.and_then(Value::as_str).is_some_and(|actual| actual != *expected)
    }) {
        return None;
    }
    let owned = identity.iter().any(|(field, expected)| field.and_then(Value::as_str) == Some(*expected));
    // Only direct rows of the selected list or grid belong to this feed.
    let (rows, grid) = upload_containers(scope).find_map(|container| {
        if let Some(rows) = container.pointer("/playlistVideoListRenderer/contents").and_then(Value::as_array) {
            Some((rows, false))
        } else if owned {
            container.pointer("/richGridRenderer/contents").and_then(Value::as_array).map(|rows| (rows, true))
        } else {
            None
        }
    })?;
    let mut seen = std::collections::HashSet::new();
    Some(rows.iter().filter_map(|row| {
        let content = if grid { row.pointer("/richItemRenderer/content")? } else { row };
        let (node, mut item) = if grid {
            if let Some(node) = content.get("shortsLockupViewModel")
                .or_else(|| content.get("shortsLockupViewModelV2"))
            {
                let tap_id = node.pointer("/onTap/innertubeCommand/reelWatchEndpoint/videoId")
                    .or_else(|| node.pointer("/onTap/reelWatchEndpoint/videoId"))?
                    .as_str()?;
                let item = super::short_lockup(node)?;
                if tap_id.is_empty() || item.id != tap_id {
                    return None;
                }
                (node, item)
            } else if let Some(node) = content.get("videoRenderer").or_else(|| content.get("gridVideoRenderer")) {
                (node, super::video_renderer(node)?)
            } else {
                let node = content.get("lockupViewModel")?;
                (node, super::lockup(node)?)
            }
        } else {
            let node = content.get("playlistVideoRenderer")?;
            (node, super::video_renderer(node)?)
        };
        let author = node["channelId"].as_str();
        if node["isPlayable"] == false || item.id.is_empty() || item.title.trim().is_empty()
            || author.is_some_and(|author| author != id)
            || item.channel_id.as_deref().is_some_and(|author| author != id)
            || (!owned && author.is_none() && item.channel_id.is_none())
            || !seen.insert(item.id.clone())
        {
            return None;
        }
        item.channel_id = Some(id.to_owned());
        Some(item)
    }).take(10).collect())
}

async fn recent(api: &Api, id: Option<&String>) -> anyhow::Result<Vec<VideoItem>> {
    let Some(id) = id else {
        return Ok(Vec::new());
    };
    let Some(suffix) = id.strip_prefix("UC") else {
        return Ok(Vec::new());
    };
    let browse = format!("VLUU{suffix}");
    let data = api
        .call_youtube_signed_in("browse", json!({"browseId":browse}))
        .await?;
    uploads(&data, id).ok_or_else(|| anyhow::anyhow!("channel uploads format unavailable"))
}

pub(super) async fn batch(api: &Api, mut ids: Vec<String>) -> anyhow::Result<HomeFeed> {
    let mut feed = HomeFeed::default();
    let mut failed = Vec::new();
    let mut succeeded = ids.is_empty();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..2 {
        if ids.is_empty() || !feed.items.is_empty() {
            break;
        }
        let (a, b, c) = tokio::join!(
            recent(api, ids.first()),
            recent(api, ids.get(1)),
            recent(api, ids.get(2))
        );
        let n = ids.len().min(3);
        let mut sources = Vec::new();
        for (id, result) in ids.drain(..n).zip([a, b, c]) {
            match result {
                Ok(items) => {
                    succeeded = true;
                    sources.push(items.into_iter());
                }
                Err(_) => failed.push(id),
            }
        }
        for _ in 0..10 {
            feed.items
                .extend(sources.iter_mut().filter_map(Iterator::next).filter(|item| seen.insert(item.id.clone())));
        }
    }
    anyhow::ensure!(succeeded, "channel uploads unavailable");
    feed.failed_more = ids.is_empty() && !failed.is_empty();
    ids.extend(failed);
    feed.subscribed_channels = Some(ids);
    Ok(feed)
}

pub(super) async fn fallback(api: &Api) -> anyhow::Result<HomeFeed> {
    let data = api
        .call_youtube_signed_in("browse", json!({"browseId":"FEchannels"}))
        .await?;
    let mut ids = Vec::new();
    channels(&data["contents"], &mut ids);
    batch(api, ids).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanded_shelf_includes_only_explicitly_subscribed_channels() {
        let first = "UCabcdefghijklmnopqrstuv";
        let second = "UCvutsrqponmlkjihgfedcba";
        let unsubscribed = "UCwabcdefghijklmnopqrstu";
        let missing = "UCxbcdefghijklmnopqrstuv";
        let unknown = "UCybcdefghijklmnopqrstuv";
        let ad = "UCzbcdefghijklmnopqrstuv";
        let recommended = "UC0bcdefghijklmnopqrstuv";
        let subscribed = |id: &str| {
            json!({
                "channelRenderer": {
                    "channelId": id,
                    "subscribeButton": {
                        "subscribeButtonRenderer": {"subscribed": true}
                    }
                }
            })
        };
        let rows = json!([
            subscribed(first),
            subscribed(second),
            subscribed(first),
            {
                "channelRenderer": {
                    "channelId": unsubscribed,
                    "subscribeButton": {
                        "subscribeButtonRenderer": {"subscribed": false}
                    }
                }
            },
            {"channelRenderer": {"channelId": missing}},
            {"channelRenderer": {"channelId": unknown, "details": {"subscribed": true}}}
        ]);
        let data = json!([
            {"shelfRenderer": {"content": {"expandedShelfContentsRenderer": {"items": rows}}}},
            {"adSlotRenderer": subscribed(ad)},
            {"shelfRenderer": subscribed(recommended)}
        ]);
        let mut ids = Vec::new();
        channels(&data, &mut ids);
        assert_eq!(ids, [first, second]);
    }

    #[test]
    fn subscriptions_exclude_recommendations_other_creators_and_duplicates() {
        let own = "UCabcdefghijklmnopqrstuv";
        let other = "UC0000000000000000000000";
        let data = json!([
            {"channelRenderer":{"channelId":own}},
            {"channelRenderer":{"channelId":own}},
            {"channelRenderer":{"channelId":other,"subscribeButton":{"subscribed":false}}},
            {"shelfRenderer":{"channelRenderer":{"channelId":other}}}
        ]);
        let mut ids = Vec::new();
        channels(&data, &mut ids);
        assert_eq!(ids, [own]);
        let item = |id: &str| {
            json!({"playlistVideoRenderer":{"title":{"simpleText":"Video"},"videoId":id,
            "shortBylineText":{"runs":[{"text":"Creator","navigationEndpoint":{"browseEndpoint":{"browseId":id}}}]}}})
        };
        let data = json!({"playlistVideoListRenderer":{"contents":[item(own),item(other)]},
            "videoRenderer":{"videoId":"unrelated","title":"Unrelated"}});
        let items = uploads(&data, own).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, own);
    }

    #[test]
    fn uploads_take_playable_direct_rows_from_the_requested_channels_grid() {
        let own = "UCabcdefghijklmnopqrstuv";
        let other = "UC0000000000000000000000";
        let short = |video_id: &str| {
            json!({"shortsLockupViewModel": {
                "onTap": {"innertubeCommand": {"reelWatchEndpoint": {"videoId": video_id}}},
                "overlayMetadata": {"primaryText": {"content": "A Short"}}
            }})
        };
        let row = |content: Value| json!({"richItemRenderer": {"content": content}});
        let mut unplayable = short("denied00001");
        unplayable["shortsLockupViewModel"]["isPlayable"] = json!(false);
        let mut no_endpoint = short("noOpen00001");
        let lockup = &mut no_endpoint["shortsLockupViewModel"];
        lockup["menuOnTap"] = lockup["onTap"].take();
        let data = json!({
            "metadata": {"channelMetadataRenderer": {"externalId": own}},
            "contents": {"twoColumnBrowseResultsRenderer": {"tabs": [
                {"tabRenderer": {"selected": false, "content": {"richGridRenderer": {
                    "contents": [row(short("otherTab001"))]
                }}}},
                {"tabRenderer": {
                    "selected": true,
                    "endpoint": {"browseEndpoint": {"browseId": own}},
                    "content": {"richGridRenderer": {"contents": [
                        row(short("shortFirst1")),
                        row(short("shortFirst1")),
                        {"richSectionRenderer": {"content": {"richShelfRenderer": {
                            "contents": [row(short("unrelated01"))]
                        }}}},
                        {"adSlotRenderer": {"contents": [row(short("adContent01"))]}},
                        row(unplayable),
                        row(no_endpoint),
                        row(json!({"videoRenderer": {
                            "videoId": "wrongOwner1",
                            "title": {"simpleText": "Another creator"},
                            "shortBylineText": {"runs": [{"text": "Other", "navigationEndpoint": {
                                "browseEndpoint": {"browseId": other}
                            }}]},
                            "navigationEndpoint": {"watchEndpoint": {"videoId": "wrongOwner1"}}
                        }})),
                        row(short("shortNext01"))
                    ]}}
                }}
            ]}}
        });
        let items = uploads(&data, own).unwrap();
        assert_eq!(
            items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(),
            ["shortFirst1", "shortNext01"]
        );
        assert!(items.iter().all(|item| item.short && item.channel_id.as_deref() == Some(own)));

        let mut unknown_owner = data.clone();
        unknown_owner["metadata"] = Value::Null;
        unknown_owner["contents"]["twoColumnBrowseResultsRenderer"]["tabs"][1]["tabRenderer"]
            ["endpoint"] = Value::Null;
        assert!(uploads(&unknown_owner, own).is_none());
        assert!(uploads(&data, other).is_none());

        let mut modern = data;
        modern["metadata"] = Value::Null;
        modern["header"] = json!({"playlistHeaderRenderer": {
            "playlistId": "UUabcdefghijklmnopqrstuv"
        }});
        let tab = &mut modern["contents"]["twoColumnBrowseResultsRenderer"]["tabs"][1]["tabRenderer"];
        tab["endpoint"] = Value::Null;
        let grid = tab["content"].take();
        tab["content"] = json!({"sectionListRenderer": {"contents": [
            {"itemSectionRenderer": {"contents": [grid]}}
        ]}});
        let items = uploads(&modern, own).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|item| item.short && item.channel_id.as_deref() == Some(own)));
        modern["header"]["playlistHeaderRenderer"]["playlistId"] = json!("UU0000000000000000000000");
        assert!(uploads(&modern, own).is_none());
    }
}
