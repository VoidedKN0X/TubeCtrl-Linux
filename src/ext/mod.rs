// SPDX-License-Identifier: GPL-3.0-only
//! The community extras Morphe and ReVanced build in: SponsorBlock, Return YouTube Dislike and
//! DeArrow. Each only gets video IDs (SponsorBlock and DeArrow just a hash prefix of them).

pub mod dearrow;
pub mod sponsorblock;

use serde_json::Value;

/// Likes and dislikes from Return YouTube Dislike (returnyoutubedislikeapi.com): YouTube hides
/// dislikes, RYD estimates them from its users' votes and the archive from before.
#[derive(Clone, Debug, Default)]
pub struct Votes {
    pub likes: u64,
    pub dislikes: u64,
}

pub async fn votes(video_id: &str) -> anyhow::Result<Option<Votes>> {
    let Some(v) = crate::yt::get_json(&format!("https://returnyoutubedislikeapi.com/votes?videoId={video_id}")).await? else { return Ok(None) };
    let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    Ok(Some(Votes { likes: n("likes"), dislikes: n("dislikes") }))
}
