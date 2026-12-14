// SPDX-License-Identifier: GPL-3.0-only
//! The subscriptions feed: each channel's public RSS feed (its 15 newest uploads, with exact
//! dates), fetched a few at a time, as NewPipe's fast mode does. A channel whose feed fails is
//! read from its Videos tab instead.

use super::models::Video;

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

fn tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}");
    let start = s.find(&open)?;
    let after = &s[start + open.len()..];
    let gt = after.find('>')?;
    if after[..gt].ends_with('/') {
        return Some("");
    }
    let body = &after[gt + 1..];
    let end = body.find(&format!("</{name}>"))?;
    Some(&body[..end])
}

fn attr<'a>(s: &'a str, name: &str, attr: &str) -> Option<&'a str> {
    let open = format!("<{name} ");
    let start = s.find(&open)?;
    let rest = &s[start..];
    let end = rest.find('>')?;
    let el = &rest[..end];
    let key = format!("{attr}=\"");
    let a = el.find(&key)? + key.len();
    let b = el[a..].find('"')?;
    Some(&el[a..a + b])
}

/// RFC 3339 ("2026-12-13T17:00:15+00:00") to Unix seconds.
pub fn parse_date(s: &str) -> Option<i64> {
    gtk::glib::DateTime::from_iso8601(s, None).ok().map(|d| d.to_unix())
}

/// The videos in an RSS feed.
pub fn parse(xml: &str) -> Vec<Video> {
    let channel_name = xml.split("<entry>").next().and_then(|h| tag(h, "title")).map(unescape).unwrap_or_default();
    let mut out = vec![];
    for e in xml.split("<entry>").skip(1) {
        let Some(id) = tag(e, "yt:videoId") else { continue };
        let channel_id = tag(e, "yt:channelId").map(|c| if c.starts_with("UC") { c.to_string() } else { format!("UC{c}") }).unwrap_or_default();
        let link = attr(e, "link", "href").unwrap_or("");
        let views = attr(e, "media:statistics", "views").and_then(|v| v.parse().ok());
        out.push(Video {
            id: id.to_string(),
            title: tag(e, "title").map(unescape).unwrap_or_default(),
            channel: tag(e, "name").map(unescape).unwrap_or_else(|| channel_name.clone()),
            channel_id,
            views,
            published_at: tag(e, "published").and_then(parse_date),
            short: link.contains("/shorts/"),
            ..Default::default()
        });
    }
    out
}

/// One channel's newest uploads.
pub async fn channel(id: &str) -> anyhow::Result<Vec<Video>> {
    match super::get_text(&format!("https://www.youtube.com/feeds/videos.xml?channel_id={id}")).await {
        Ok(xml) if xml.contains("<feed") => Ok(parse(&xml)),
        _ => {
            // The feed is down now and then: the Videos tab instead (no exact dates there).
            let c = super::models::Channel { id: id.to_string(), ..Default::default() };
            let p = super::channel::tab(id, super::channel::TABS[0].1, &c).await?;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            Ok(p.videos()
                .into_iter()
                .map(|mut v| {
                    v.published_at = super::text::parse_relative(&v.published).map(|(n, u)| now - n as i64 * super::text::unit_seconds(u));
                    v
                })
                .collect())
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rss() {
        let xml = r#"<feed><title>Chan &amp; Co</title><entry><id>yt:video:abc</id><yt:videoId>abc</yt:videoId><yt:channelId>UCxyz</yt:channelId><title>A &quot;video&quot;</title><link rel="alternate" href="https://www.youtube.com/shorts/abc"/><author><name>Chan &amp; Co</name></author><published>2026-12-13T17:00:15+00:00</published><media:group><media:community><media:statistics views="1234"/></media:community></media:group></entry></feed>"#;
        let v = super::parse(xml);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].title, "A \"video\"");
        assert_eq!(v[0].channel, "Chan & Co");
        assert_eq!(v[0].views, Some(1234));
        assert!(v[0].short);
        assert_eq!(v[0].published_at, Some(1797181215));
    }
}
