use cadence_core::{Track, YtCollection, YtShelf, stable_track_id};
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

pub fn collect_objects<'a>(root: &'a Value, key: &str, out: &mut Vec<&'a serde_json::Map<String, Value>>) {
    match root {
        Value::Object(map) => {
            if let Some(Value::Object(inner)) = map.get(key) {
                out.push(inner);
            }
            for v in map.values() {
                collect_objects(v, key, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_objects(v, key, out);
            }
        }
        _ => {}
    }
}

pub fn find_first_obj<'a>(root: &'a Value, key: &str) -> Option<&'a serde_json::Map<String, Value>> {
    match root {
        Value::Object(map) => {
            if let Some(Value::Object(inner)) = map.get(key) {
                return Some(inner);
            }
            for v in map.values() {
                if let Some(found) = find_first_obj(v, key) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(|v| find_first_obj(v, key)),
        _ => None,
    }
}

pub fn runs_text(val: &Value) -> String {
    val.get("runs")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("text").and_then(Value::as_str))
                .collect::<String>()
        })
        .unwrap_or_default()
}

pub fn thumb_url(val: &Value) -> Option<String> {
    let mut best: Option<String> = None;
    fn walk(v: &Value, best: &mut Option<String>) {
        match v {
            Value::Object(map) => {
                if let Some(Value::Array(arr)) = map.get("thumbnails") {
                    if let Some(url) = arr.last().and_then(|t| t.get("url")).and_then(Value::as_str) {
                        *best = Some(url.to_string());
                    }
                }
                for child in map.values() {
                    walk(child, best);
                }
            }
            Value::Array(arr) => {
                for child in arr {
                    walk(child, best);
                }
            }
            _ => {}
        }
    }
    walk(val, &mut best);
    best.map(|u| hi_res_thumbnail(&u, 544))
}

pub fn hi_res_thumbnail(url: &str, size: u32) -> String {
    static GOOGLE_SIZE_RE: OnceLock<Regex> = OnceLock::new();
    let re = GOOGLE_SIZE_RE.get_or_init(|| Regex::new(r"=w\d+-h\d+[^&\s]*").unwrap());
    if url.contains("lh3.googleusercontent.com") || url.contains("yt3.ggpht.com") {
        re.replace(url, format!("=w{size}-h{size}-l90-rj").as_str())
            .into_owned()
    } else {
        url.to_string()
    }
}

pub fn parse_duration_ms(text: &str) -> u64 {
    let parts: Vec<u64> = text
        .trim()
        .split(':')
        .filter_map(|p| p.parse::<u64>().ok())
        .collect();
    match parts.as_slice() {
        [m, s] => (m * 60 + s) * 1000,
        [h, m, s] => (h * 3600 + m * 60 + s) * 1000,
        _ => 0,
    }
}

pub fn normalize_browse_id(id: &str) -> String {
    if id.starts_with("PL") || id.starts_with("RD") || id.starts_with("OLAK") {
        format!("VL{id}")
    } else {
        id.to_string()
    }
}

pub fn type_for_browse_id(id: &str) -> &'static str {
    if id.starts_with("MPREb") || id.starts_with("OLAK") || id.starts_with("VLOLAK") {
        "ALBUM"
    } else if id.starts_with("UC") {
        "ARTIST"
    } else {
        "PLAYLIST"
    }
}

pub fn parse_responsive_song(obj: &serde_json::Map<String, Value>) -> Option<Track> {
    let val = Value::Object(obj.clone());
    let video_id = find_first_obj(&val, "watchEndpoint")
        .and_then(|w| w.get("videoId"))
        .and_then(Value::as_str)?
        .to_string();

    let flex = obj.get("flexColumns").and_then(Value::as_array)?;
    let title = flex
        .first()
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|r| r.get("text"))
        .map(runs_text)
        .filter(|s| !s.trim().is_empty())?;

    let subtitle_raw = flex
        .get(1)
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|r| r.get("text"))
        .map(runs_text)
        .unwrap_or_default();

    let parts: Vec<&str> = subtitle_raw
        .split(" • ")
        .map(str::trim)
        .filter(|s| !s.is_empty() && !matches!(*s, "Song" | "Video" | "Single" | "EP"))
        .collect();

    let mut artist = String::new();
    let mut album = String::new();
    let mut duration_ms = 0u64;

    for p in parts {
        let dur = parse_duration_ms(p);
        if dur > 0 {
            duration_ms = dur;
        } else if artist.is_empty() {
            artist = p.to_string();
        } else if album.is_empty() {
            album = p.to_string();
        }
    }

    if artist.is_empty() {
        artist = "YouTube Music".to_string();
    }
    if album.is_empty() {
        album = "YouTube Music".to_string();
    }

    let art = thumb_url(&val);
    Some(Track {
        id: stable_track_id(&video_id),
        title,
        artist: artist.clone(),
        album: album.clone(),
        album_id: stable_track_id(&format!("ytalbum::{album}::{artist}")),
        duration_ms,
        content_uri: Some(format!("yt://{video_id}")),
        art_uri: art,
        palette_key: "terracotta".to_string(),
        codec_label: "YT Music".to_string(),
        is_lossless: false,
        lyrics: Vec::new(),
        yt_video_id: Some(video_id),
        synced_lyrics: Vec::new(),
        motion_poster_url: None,
    })
}

pub fn parse_responsive_collection(obj: &serde_json::Map<String, Value>) -> Option<YtCollection> {
    let val = Value::Object(obj.clone());
    let browse_id = find_first_obj(&val, "browseEndpoint")
        .and_then(|b| b.get("browseId"))
        .and_then(Value::as_str)
        .map(normalize_browse_id)?;
    let flex = obj.get("flexColumns").and_then(Value::as_array)?;
    let title = flex
        .first()
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|r| r.get("text"))
        .map(runs_text)
        .filter(|s| !s.trim().is_empty())?;
    let subtitle = flex
        .get(1)
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|r| r.get("text"))
        .map(runs_text)
        .unwrap_or_default();
    Some(YtCollection {
        kind: type_for_browse_id(&browse_id).to_string(),
        browse_id,
        title,
        subtitle,
        art_uri: thumb_url(&val),
    })
}

pub fn parse_carousels(root: &Value) -> Vec<YtShelf> {
    let mut carousels = Vec::new();
    collect_objects(root, "musicCarouselShelfRenderer", &mut carousels);
    let mut shelves = Vec::new();

    for c in carousels {
        let title = c
            .get("header")
            .and_then(|h| h.get("musicCarouselShelfBasicHeaderRenderer"))
            .and_then(|r| r.get("title"))
            .map(runs_text)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Quick picks".to_string());

        let val = Value::Object(c.clone());
        let mut tracks = Vec::new();
        let mut collections = Vec::new();
        let mut seen_tracks = HashSet::new();
        let mut seen_cols = HashSet::new();

        let mut resp = Vec::new();
        collect_objects(&val, "musicResponsiveListItemRenderer", &mut resp);
        for item in resp {
            if let Some(t) = parse_responsive_song(item) {
                if let Some(vid) = &t.yt_video_id {
                    if seen_tracks.insert(vid.clone()) {
                        tracks.push(t);
                    }
                }
            }
        }

        let mut two_rows = Vec::new();
        collect_objects(&val, "musicTwoRowItemRenderer", &mut two_rows);
        for item in two_rows {
            let item_val = Value::Object(item.clone());
            let item_title = item.get("title").map(runs_text).unwrap_or_default();
            if item_title.trim().is_empty() {
                continue;
            }
            let sub = item.get("subtitle").map(runs_text).unwrap_or_default();
            let art = thumb_url(&item_val);
            if let Some(vid) = find_first_obj(&item_val, "watchEndpoint")
                .and_then(|w| w.get("videoId"))
                .and_then(Value::as_str)
            {
                if seen_tracks.insert(vid.to_string()) {
                    tracks.push(Track {
                        id: stable_track_id(vid),
                        title: item_title,
                        artist: if sub.is_empty() { "YouTube Music".into() } else { sub },
                        album: "YouTube Music".into(),
                        album_id: stable_track_id(vid),
                        duration_ms: 0,
                        content_uri: Some(format!("yt://{vid}")),
                        art_uri: art,
                        palette_key: "terracotta".into(),
                        codec_label: "YT Music".into(),
                        is_lossless: false,
                        lyrics: Vec::new(),
                        yt_video_id: Some(vid.to_string()),
                        synced_lyrics: Vec::new(),
                        motion_poster_url: None,
                    });
                }
            } else if let Some(bid) = find_first_obj(&item_val, "browseEndpoint")
                .and_then(|b| b.get("browseId"))
                .and_then(Value::as_str)
            {
                let norm = normalize_browse_id(bid);
                if seen_cols.insert(norm.clone()) {
                    collections.push(YtCollection {
                        kind: type_for_browse_id(&norm).to_string(),
                        browse_id: norm,
                        title: item_title,
                        subtitle: sub,
                        art_uri: art,
                    });
                }
            }
        }

        if !tracks.is_empty() || !collections.is_empty() {
            shelves.push(YtShelf {
                title,
                tracks,
                collections,
            });
        }
    }
    shelves
}

pub fn parse_panel_item(obj: &serde_json::Map<String, Value>) -> Option<Track> {
    let val = Value::Object(obj.clone());
    let video_id = obj.get("videoId").and_then(Value::as_str)?.to_string();
    let title = obj.get("title").map(runs_text).filter(|s| !s.trim().is_empty())?;
    let sub = obj
        .get("longBylineText")
        .or_else(|| obj.get("shortBylineText"))
        .map(runs_text)
        .unwrap_or_default();
    let parts: Vec<&str> = sub.split(" • ").map(str::trim).collect();
    let artist = parts.first().copied().filter(|s| !s.is_empty()).unwrap_or("YouTube Music").to_string();
    let album = parts.get(1).copied().filter(|s| !s.is_empty()).unwrap_or("YouTube Music").to_string();
    let duration_ms = obj
        .get("lengthText")
        .map(runs_text)
        .map(|t| parse_duration_ms(&t))
        .unwrap_or(0);
    Some(Track {
        id: stable_track_id(&video_id),
        title,
        artist: artist.clone(),
        album: album.clone(),
        album_id: stable_track_id(&format!("ytalbum::{album}::{artist}")),
        duration_ms,
        content_uri: Some(format!("yt://{video_id}")),
        art_uri: thumb_url(&val),
        palette_key: "terracotta".into(),
        codec_label: "YT Music".into(),
        is_lossless: false,
        lyrics: Vec::new(),
        yt_video_id: Some(video_id),
        synced_lyrics: Vec::new(),
        motion_poster_url: None,
    })
}
