//! Artwork and links from the public iTunes Search API, cached per track so a
//! song costs one small request the first time and nothing afterwards.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

const CACHE_LIMIT: usize = 400;

#[derive(Clone, Debug)]
pub struct Lookup {
    pub artwork: Option<String>,
    pub song_url: String,
    pub artist_url: String,
    pub search_url: String,
}

pub struct ItunesClient {
    agent: ureq::Agent,
    cache: HashMap<String, Lookup>,
}

impl ItunesClient {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(6)))
            .user_agent("AppleMusicCord/2.0")
            .build();
        Self {
            agent: config.new_agent(),
            cache: HashMap::new(),
        }
    }

    pub fn lookup(&mut self, artist: &str, title: &str) -> Lookup {
        let key = format!("{artist} {title}");
        if let Some(hit) = self.cache.get(&key) {
            return hit.clone();
        }
        let search_url = format!("https://music.apple.com/us/search?term={}", encode(&key));
        let mut result = Lookup {
            artwork: None,
            song_url: search_url.clone(),
            artist_url: format!("https://music.apple.com/us/search?term={}", encode(artist)),
            search_url,
        };

        let response = self
            .agent
            .get("https://itunes.apple.com/search")
            .query("term", &key)
            .query("media", "music")
            .query("entity", "song")
            .query("limit", "1")
            .call();
        let body = match response {
            Ok(mut resp) => resp.body_mut().read_json::<Value>().ok(),
            Err(e) => {
                // Offline or timed out: answer with the fallback links but do not
                // cache, so the next play of this song tries again.
                crate::log::log(format!("iTunes lookup failed: {e}"));
                return result;
            }
        };
        if let Some(first) = body
            .as_ref()
            .and_then(|b| b.get("results"))
            .and_then(Value::as_array)
            .and_then(|a| a.first())
        {
            if let Some(art) = first.get("artworkUrl100").and_then(Value::as_str) {
                result.artwork = Some(art.replace("100x100", "512x512"));
            }
            if let Some(url) = first.get("trackViewUrl").and_then(Value::as_str) {
                result.song_url = clean_link(url);
            }
            if let Some(url) = first.get("artistViewUrl").and_then(Value::as_str) {
                result.artist_url = clean_link(url);
            }
        }

        if self.cache.len() >= CACHE_LIMIT {
            self.cache.clear();
        }
        self.cache.insert(key, result.clone());
        result
    }
}

/// Turn an itunes.apple.com store link into a clean music.apple.com link,
/// keeping only the `i=` song id so albums open on the right track.
fn clean_link(url: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    let path = base
        .strip_prefix("https://")
        .or_else(|| base.strip_prefix("http://"))
        .and_then(|rest| rest.split_once('/'))
        .map(|(_, path)| path)
        .unwrap_or("");
    let song_id = query
        .into_iter()
        .flat_map(|q| q.split('&'))
        .find_map(|pair| pair.strip_prefix("i="))
        .filter(|id| !id.is_empty());
    match song_id {
        Some(id) => format!("https://music.apple.com/{path}?i={id}"),
        None => format!("https://music.apple.com/{path}"),
    }
}

/// Percent-encode for a query value (RFC 3986 unreserved characters kept).
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
