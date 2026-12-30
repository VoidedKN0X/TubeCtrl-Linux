// SPDX-License-Identifier: GPL-3.0-only
//! YouTube links: youtube.com/watch, youtu.be, /shorts/, /live/, /embed/, music.youtube.com,
//! m.youtube.com, /channel/, /@handle, /c/, /user/, /playlist, vnd.youtube: and a bare ID.

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A video and where to start (seconds).
    Video(String, Option<u32>),
    Short(String),
    /// A channel ID ("UC…") or a path to resolve ("@handle", "c/name").
    Channel(String),
    Playlist(String),
    Search(String),
}

fn valid_id(s: &str) -> bool {
    s.len() == 11 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// "1h2m3s", "90", "90s" → seconds.
fn parse_t(t: &str) -> Option<u32> {
    if let Ok(n) = t.trim_end_matches('s').parse::<u32>() {
        return Some(n);
    }
    let mut total = 0u32;
    let mut num = String::new();
    for c in t.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            let n: u32 = num.parse().ok()?;
            num.clear();
            total += n * match c {
                'h' => 3600,
                'm' => 60,
                's' => 1,
                _ => return None,
            };
        }
    }
    Some(total)
}

pub fn parse(input: &str) -> Option<Target> {
    let s = input.trim();
    if valid_id(s) {
        return Some(Target::Video(s.to_string(), None));
    }
    // vnd.youtube:ID, vnd.youtube://ID, vnd.youtube://www.youtube.com/watch?v=…, and the same with youtube:
    let s = if let Some(rest) = s.strip_prefix("vnd.youtube:").or_else(|| s.strip_prefix("youtube:")) {
        let rest = rest.trim_start_matches('/');
        if valid_id(rest.split(['?', '&']).next().unwrap_or("")) {
            return Some(Target::Video(rest[..11].to_string(), None));
        }
        format!("https://{rest}")
    } else if s.starts_with("http://") || s.starts_with("https://") {
        s.to_string()
    } else if s.contains("youtube.com/") || s.contains("youtu.be/") {
        format!("https://{s}")
    } else {
        return None;
    };
    let u = url::Url::parse(&s).ok()?;
    let host = u.host_str()?.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("music.").to_string();
    let q = |k: &str| u.query_pairs().find(|(a, _)| a == k).map(|(_, v)| v.to_string());
    let t = q("t").or_else(|| q("start")).and_then(|t| parse_t(&t));
    let segs: Vec<&str> = u.path_segments().map(|p| p.filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    if host == "youtu.be" {
        let id = segs.first()?;
        return valid_id(id).then(|| Target::Video(id.to_string(), t));
    }
    if host != "youtube.com" && host != "youtube-nocookie.com" {
        return None;
    }
    match segs.first().copied() {
        Some("watch") => {
            let id = q("v")?;
            if valid_id(&id) {
                return Some(Target::Video(id, t));
            }
            q("list").map(Target::Playlist)
        }
        Some("shorts") => segs.get(1).filter(|i| valid_id(i)).map(|i| Target::Short(i.to_string())),
        Some("live") | Some("embed") | Some("v") | Some("e") => segs.get(1).filter(|i| valid_id(i)).map(|i| Target::Video(i.to_string(), t)),
        Some("playlist") => q("list").map(Target::Playlist),
        Some("channel") => segs.get(1).map(|c| Target::Channel(c.to_string())),
        Some("c") | Some("user") => segs.get(1).map(|c| Target::Channel(format!("{}/{}", segs[0], c))),
        Some("results") => q("search_query").map(Target::Search),
        Some(h) if h.starts_with('@') => Some(Target::Channel(h.to_string())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        assert_eq!(parse("https://youtu.be/dQw4w9WgXcQ?t=42"), Some(Target::Video("dQw4w9WgXcQ".into(), Some(42))));
        assert_eq!(parse("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1m30s"), Some(Target::Video("dQw4w9WgXcQ".into(), Some(90))));
        assert_eq!(parse("https://m.youtube.com/shorts/CzMkJSoHn1U"), Some(Target::Short("CzMkJSoHn1U".into())));
        assert_eq!(parse("vnd.youtube:dQw4w9WgXcQ"), Some(Target::Video("dQw4w9WgXcQ".into(), None)));
        assert_eq!(parse("youtube:dQw4w9WgXcQ"), Some(Target::Video("dQw4w9WgXcQ".into(), None)));
        // (GIO makes this of the line above.)
        assert_eq!(parse("youtube:///dQw4w9WgXcQ"), Some(Target::Video("dQw4w9WgXcQ".into(), None)));
        assert_eq!(parse("https://www.youtube.com/@LinusTechTips"), Some(Target::Channel("@LinusTechTips".into())));
        assert_eq!(parse("https://www.youtube.com/playlist?list=PL123"), Some(Target::Playlist("PL123".into())));
        assert_eq!(parse("youtube.com/channel/UCXuqSBlHAE6Xw-yeJA0Tunw"), Some(Target::Channel("UCXuqSBlHAE6Xw-yeJA0Tunw".into())));
        assert_eq!(parse("https://music.youtube.com/watch?v=dQw4w9WgXcQ"), Some(Target::Video("dQw4w9WgXcQ".into(), None)));
        assert_eq!(parse("https://example.com/watch?v=dQw4w9WgXcQ"), None);
    }
}
