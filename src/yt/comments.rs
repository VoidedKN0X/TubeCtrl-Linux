// SPDX-License-Identifier: GPL-3.0-only
//! Comments, read only: the threads in YouTube's order, their replies, top or newest first.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::text::{field, str_at};

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct Comment {
    pub id: String,
    pub author: String,
    pub author_id: String,
    pub avatar: Option<String>,
    pub text: String,
    pub published: String,
    pub likes: String,
    pub reply_count: String,
    pub replies_token: Option<String>,
    pub pinned: bool,
    pub by_creator: bool,
    pub hearted: bool,
}

#[derive(Clone, Debug, Default)]
pub struct CommentPage {
    pub comments: Vec<Comment>,
    pub next: Option<String>,
    /// The token for "Newest first" (and "Top"), from the first page.
    pub sort_tokens: Vec<(String, String)>,
}

fn payloads(v: &Value) -> HashMap<String, Value> {
    let mut map = HashMap::new();
    for m in v.pointer("/frameworkUpdates/entityBatchUpdate/mutations").and_then(Value::as_array).into_iter().flatten() {
        if let Some(p) = m.pointer("/payload/commentEntityPayload") {
            if let Some(k) = m.get("entityKey").and_then(Value::as_str).or_else(|| p.get("key").and_then(Value::as_str)) {
                map.insert(k.to_string(), p.clone());
            }
        }
    }
    map
}

fn from_payload(p: &Value) -> Comment {
    let props = p.get("properties").cloned().unwrap_or(Value::Null);
    let author = p.get("author").cloned().unwrap_or(Value::Null);
    let toolbar = p.get("toolbar").cloned().unwrap_or(Value::Null);
    Comment {
        id: props.get("commentId").and_then(Value::as_str).unwrap_or("").into(),
        author: author.get("displayName").and_then(Value::as_str).unwrap_or("").into(),
        author_id: author.get("channelId").and_then(Value::as_str).unwrap_or("").into(),
        avatar: author.get("avatarThumbnailUrl").and_then(Value::as_str).map(str::to_string),
        text: str_at(&props, "/content/content").unwrap_or("").into(),
        published: props.get("publishedTime").and_then(Value::as_str).unwrap_or("").into(),
        likes: toolbar.get("likeCountNotliked").and_then(Value::as_str).unwrap_or("").trim().into(),
        reply_count: toolbar.get("replyCount").and_then(Value::as_str).unwrap_or("").trim().into(),
        by_creator: author.get("isCreator").and_then(Value::as_bool).unwrap_or(false),
        hearted: toolbar.get("heartActiveTooltip").and_then(Value::as_str).is_some_and(|s| !s.is_empty()),
        ..Default::default()
    }
}

fn token_of(c: &Value) -> Option<String> {
    str_at(c, "/continuationEndpoint/continuationCommand/token").or_else(|| str_at(c, "/button/buttonRenderer/command/continuationCommand/token")).map(str::to_string)
}

/// One page of comments (or replies) from `token`.
pub async fn page(token: &str) -> anyhow::Result<CommentPage> {
    let v = super::watch("next", json!({ "continuation": token })).await?;
    Ok(parse(&v))
}

pub fn parse(v: &Value) -> CommentPage {
    let map = payloads(v);
    let mut out = CommentPage::default();
    let mut lists: Vec<&Value> = vec![];
    for e in v.get("onResponseReceivedEndpoints").and_then(Value::as_array).into_iter().flatten() {
        for key in ["reloadContinuationItemsCommand", "appendContinuationItemsAction"] {
            if let Some(items) = e.get(key).and_then(|x| x.get("continuationItems")) {
                lists.push(items);
            }
        }
    }
    for list in lists {
        for it in list.as_array().into_iter().flatten() {
            if let Some(th) = it.get("commentThreadRenderer") {
                let key = str_at(th, "/commentViewModel/commentViewModel/commentKey").unwrap_or("");
                let Some(p) = map.get(key) else { continue };
                let mut c = from_payload(p);
                c.pinned = th.get("renderingPriority").and_then(Value::as_str) == Some("RENDERING_PRIORITY_PINNED_COMMENT") || th.pointer("/commentViewModel/commentViewModel/pinnedText").is_some();
                if let Some(rep) = th.pointer("/replies/commentRepliesRenderer/contents").and_then(Value::as_array) {
                    c.replies_token = rep.iter().find_map(|r| r.get("continuationItemRenderer").and_then(token_of));
                }
                out.comments.push(c);
            } else if let Some(cv) = it.get("commentViewModel") {
                // A reply.
                let key = cv.get("commentKey").and_then(Value::as_str).unwrap_or("");
                if let Some(p) = map.get(key) {
                    out.comments.push(from_payload(p));
                }
            } else if let Some(c) = it.get("continuationItemRenderer") {
                out.next = token_of(c);
            }
        }
    }
    // "Top" and "Newest first", wherever the header put them.
    if let Some(items) = super::parse::find(v, "sortFilterSubMenuRenderer").and_then(|m| m.get("subMenuItems")).and_then(Value::as_array) {
        for i in items {
            if let Some(t) = str_at(i, "/serviceEndpoint/continuationCommand/token") {
                out.sort_tokens.push((field(i, "title"), t.to_string()));
            }
        }
    }
    out
}
