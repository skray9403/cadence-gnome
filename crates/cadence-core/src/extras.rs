use crate::models::{ListeningStatsSnapshot, StatRankItem, Track, YtCollection};
use chrono::{Datelike, Duration, Local, TimeZone};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MAX_PINS: usize = 6;
const MAX_STAT_EVENTS: usize = 1200;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlayEvent {
    title: String,
    artist: String,
    album: String,
    #[serde(default)]
    art_uri: String,
    duration_ms: u64,
    ts_ms: i64,
}

#[derive(Debug, Clone)]
pub struct CadenceExtrasStore {
    data_dir: PathBuf,
}

impl CadenceExtrasStore {
    pub fn xdg_default() -> Self {
        let data_dir = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cadence-music");
        Self { data_dir }
    }

    pub fn at_dir(dir: impl AsRef<Path>) -> Self {
        Self {
            data_dir: dir.as_ref().to_path_buf(),
        }
    }

    fn pins_file(&self) -> PathBuf {
        self.data_dir.join("cadence_pins.json")
    }

    fn stats_file(&self) -> PathBuf {
        self.data_dir.join("cadence_stats.json")
    }

    fn favorites_file(&self) -> PathBuf {
        self.data_dir.join("cadence_favorites.json")
    }

    pub fn load_pins(&self) -> Vec<YtCollection> {
        fs::read_to_string(self.pins_file())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn toggle_pin(&self, collection: YtCollection) -> Vec<YtCollection> {
        let mut current = self.load_pins();
        if let Some(idx) = current.iter().position(|c| c.browse_id == collection.browse_id) {
            current.remove(idx);
        } else {
            current.insert(0, collection);
            current.truncate(MAX_PINS);
        }
        let _ = self.atomic_write(&self.pins_file(), &current);
        current
    }

    pub fn load_favorites(&self) -> HashSet<i64> {
        fs::read_to_string(self.favorites_file())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn toggle_favorite(&self, track_id: i64) -> HashSet<i64> {
        let mut favs = self.load_favorites();
        if !favs.remove(&track_id) {
            favs.insert(track_id);
        }
        let _ = self.atomic_write(&self.favorites_file(), &favs);
        favs
    }

    pub fn record_play(&self, track: &Track) -> ListeningStatsSnapshot {
        let mut events: Vec<PlayEvent> = fs::read_to_string(self.stats_file())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let dur_ms = if track.duration_ms > 15_000 {
            track.duration_ms
        } else {
            180_000
        };
        events.push(PlayEvent {
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            art_uri: track.art_uri.clone().unwrap_or_default(),
            duration_ms: dur_ms,
            ts_ms: Local::now().timestamp_millis(),
        });
        if events.len() > MAX_STAT_EVENTS {
            let drain = events.len() - MAX_STAT_EVENTS;
            events.drain(0..drain);
        }
        let _ = self.atomic_write(&self.stats_file(), &events);
        compute_stats(&events)
    }

    pub fn load_stats(&self) -> ListeningStatsSnapshot {
        let events: Vec<PlayEvent> = fs::read_to_string(self.stats_file())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        compute_stats(&events)
    }

    fn atomic_write<T: Serialize>(&self, path: &Path, val: &T) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_string_pretty(val)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(&tmp, body)?;
        fs::rename(tmp, path)?;
        Ok(())
    }
}

fn compute_stats(events: &[PlayEvent]) -> ListeningStatsSnapshot {
    if events.is_empty() {
        return ListeningStatsSnapshot::default();
    }
    let mut total_ms = 0u64;
    let mut artist_counts: HashMap<String, (usize, u64, Option<String>)> = HashMap::new();
    let mut album_counts: HashMap<String, (String, String, usize, u64, Option<String>)> = HashMap::new();
    let mut active_days: HashSet<(i32, u32)> = HashSet::new();

    for ev in events {
        let artist = if ev.artist.trim().is_empty() {
            "Unknown Artist".to_string()
        } else {
            ev.artist.trim().to_string()
        };
        let raw_album = ev.album.trim();
        let album = if raw_album.is_empty()
            || raw_album.eq_ignore_ascii_case("YouTube Music")
            || raw_album.eq_ignore_ascii_case("Unknown Album")
        {
            "Single".to_string()
        } else {
            raw_album.to_string()
        };
        let art = (!ev.art_uri.is_empty()).then(|| ev.art_uri.clone());
        let dur = ev.duration_ms.max(10_000);
        total_ms += dur;
        if let Some(dt) = Local.timestamp_millis_opt(ev.ts_ms).single() {
            active_days.insert((dt.year(), dt.ordinal()));
        }
        let a_entry = artist_counts.entry(artist.clone()).or_insert((0, 0, None));
        a_entry.0 += 1;
        a_entry.1 += dur;
        if art.is_some() {
            a_entry.2 = art.clone();
        }
        let alb_key = format!("{album}|{artist}");
        let alb_entry = album_counts
            .entry(alb_key)
            .or_insert((album, artist, 0, 0, None));
        alb_entry.2 += 1;
        alb_entry.3 += dur;
        if art.is_some() {
            alb_entry.4 = art;
        }
    }

    let mut streak = 0usize;
    let mut cursor = Local::now().date_naive();
    for offset in 0..=365 {
        let key = (cursor.year(), cursor.ordinal());
        if active_days.contains(&key) {
            streak += 1;
            cursor -= Duration::days(1);
        } else if offset == 0 {
            cursor -= Duration::days(1);
        } else {
            break;
        }
    }

    let mut top_artists: Vec<_> = artist_counts.into_iter().collect();
    top_artists.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| b.1.1.cmp(&a.1.1)));
    let top_artists = top_artists
        .into_iter()
        .take(5)
        .map(|(name, (plays, ms, art_uri))| {
            let mins = (ms / 60_000).max(1);
            StatRankItem {
                name,
                subtitle: format!("{plays} plays · {mins} min"),
                art_uri,
                play_count: plays,
                total_ms: ms,
            }
        })
        .collect();

    let mut top_albums: Vec<_> = album_counts.into_values().collect();
    top_albums.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.3.cmp(&a.3)));
    let top_albums = top_albums
        .into_iter()
        .take(5)
        .map(|(album, artist, plays, ms, art_uri)| StatRankItem {
            name: album,
            subtitle: format!("{artist} · {plays} plays"),
            art_uri,
            play_count: plays,
            total_ms: ms,
        })
        .collect();

    ListeningStatsSnapshot {
        total_plays: events.len(),
        total_minutes: total_ms / 60_000,
        streak_days: streak,
        top_artists,
        top_albums,
    }
}

pub struct CleanStudioGuard;

impl CleanStudioGuard {
    const JUNK_TOKENS: &'static [&'static str] = &[
        "lyric video",
        "lyrics video",
        "official video",
        "reaction",
        "1 hour",
        "10 hours",
        "slowed",
        "reverb",
        "nightcore",
        "karaoke",
        "cover by",
        "live at",
        "live from",
        "concert",
        "full album",
        "unplugged",
        "fan made",
        "jukebox",
    ];

    pub fn is_clean_studio_track(track: &Track) -> bool {
        if track.duration_ms > 9 * 60_000 {
            return false;
        }
        let lower = format!("{} {}", track.title, track.artist).to_lowercase();
        !Self::JUNK_TOKENS.iter().any(|tok| lower.contains(tok))
    }

    pub fn filter_if_enabled(tracks: Vec<Track>, enabled: bool) -> Vec<Track> {
        if !enabled {
            return tracks;
        }
        let filtered: Vec<Track> = tracks
            .iter()
            .filter(|t| Self::is_clean_studio_track(t))
            .cloned()
            .collect();
        if filtered.is_empty() {
            tracks
        } else {
            filtered
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPlaylist {
    pub playlist_name: String,
    pub yt_browse_id: Option<String>,
    pub art_uri: Option<String>,
    pub track_queries: Vec<String>,
}

pub struct PlaylistImporter;

impl PlaylistImporter {
    pub async fn parse_url(raw_url: &str) -> Option<ParsedPlaylist> {
        let url = raw_url.trim();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return None;
        }
        static YT_LIST_RE: OnceLock<Regex> = OnceLock::new();
        let yt_re = YT_LIST_RE.get_or_init(|| Regex::new(r"[?&]list=([A-Za-z0-9_-]+)").unwrap());
        if let Some(caps) = yt_re.captures(url) {
            let list_id = &caps[1];
            let browse_id = if list_id.starts_with("VL") {
                list_id.to_string()
            } else {
                format!("VL{list_id}")
            };
            return Some(ParsedPlaylist {
                playlist_name: "YouTube Playlist".to_string(),
                yt_browse_id: Some(browse_id),
                art_uri: None,
                track_queries: Vec::new(),
            });
        }

        let client = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) AppleWebKit/605.1.15 Safari/605.1.15")
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .ok()?;
        let html = client.get(url).send().await.ok()?.text().await.ok()?;
        Some(Self::parse_html(&html))
    }

    pub fn parse_html(html: &str) -> ParsedPlaylist {
        static TITLE_RE: OnceLock<Regex> = OnceLock::new();
        static IMAGE_RE: OnceLock<Regex> = OnceLock::new();
        static PAIR_RES: OnceLock<Vec<Regex>> = OnceLock::new();

        let title_re = TITLE_RE.get_or_init(|| {
            Regex::new(r#"<meta\s+(?:property="og:title"|name="twitter:title")\s+content="([^"]+)""#).unwrap()
        });
        let image_re = IMAGE_RE.get_or_init(|| {
            Regex::new(r#"<meta\s+(?:property="og:image"|name="twitter:image")\s+content="([^"]+)""#).unwrap()
        });
        let pair_res = PAIR_RES.get_or_init(|| {
            vec![
                Regex::new(r#""title"\s*:\s*"([^"]{1,110})"[^\]]{0,320}?"artistName"\s*:\s*"([^"]{1,80})""#).unwrap(),
                Regex::new(r#""title"\s*:\s*"([^"]{1,110})"[^\]]{0,260}?"subtitleLinks"\s*:\s*\[\s*\{\s*"title"\s*:\s*"([^"]{1,80})""#).unwrap(),
                Regex::new(r#""name"\s*:\s*"([^"]{2,90})"[^\}]{0,180}?"byArtist"\s*:\s*\[?\s*\{\s*[^\}]{0,80}?"name"\s*:\s*"([^"]{2,70})""#).unwrap(),
                Regex::new(r#""trackName"\s*:\s*"([^"]{2,90})"[^\}]{0,200}?"artistName"\s*:\s*"([^"]{2,70})""#).unwrap(),
            ]
        });

        let name = title_re
            .captures(html)
            .map(|c| {
                c[1].replace("&amp;", "&")
                    .replace("&#39;", "'")
                    .replace("&quot;", "\"")
                    .split(" - playlist")
                    .next()
                    .unwrap_or("")
                    .split(" on Apple Music")
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string()
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Imported Playlist".to_string());

        let mut queries = Vec::new();
        let mut seen = HashSet::new();
        for re in pair_res {
            for caps in re.captures_iter(html) {
                let t = caps[1].replace("\\u0026", "&").replace("\\\"", "\"").trim().to_string();
                let a = caps[2].replace("\\u0026", "&").replace("\\\"", "\"").trim().to_string();
                if !t.is_empty() && !a.is_empty() && !t.eq_ignore_ascii_case(&name) {
                    let q = format!("{t} {a}");
                    if seen.insert(q.clone()) {
                        queries.push(q);
                    }
                }
                if queries.len() >= 150 {
                    break;
                }
            }
            if queries.len() >= 15 {
                break;
            }
        }

        let art_uri = image_re.captures(html).map(|c| {
            c[1].replace("{w}", "1200")
                .replace("{h}", "1200")
                .replace("{f}", "jpg")
        });

        ParsedPlaylist {
            playlist_name: name,
            yt_browse_id: None,
            art_uri,
            track_queries: queries,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_track(title: &str, duration_ms: u64) -> Track {
        Track {
            id: 1,
            title: title.into(),
            artist: "Artist".into(),
            album: "Album".into(),
            album_id: 10,
            duration_ms,
            content_uri: None,
            art_uri: None,
            palette_key: "terracotta".into(),
            codec_label: "FLAC".into(),
            is_lossless: true,
            lyrics: vec![],
            yt_video_id: None,
            synced_lyrics: vec![],
            motion_poster_url: None,
        }
    }

    #[test]
    fn clean_studio_guard_filters_junk_and_long_tracks() {
        assert!(CleanStudioGuard::is_clean_studio_track(&sample_track("Midnight City", 240_000)));
        assert!(!CleanStudioGuard::is_clean_studio_track(&sample_track("Midnight City (Slowed + Reverb)", 240_000)));
        assert!(!CleanStudioGuard::is_clean_studio_track(&sample_track("Full Concert", 12 * 60_000)));
    }

    #[test]
    fn pins_and_stats_persist() {
        let dir = std::env::temp_dir().join(format!("cadence_extras_test_{}", std::process::id()));
        let store = CadenceExtrasStore::at_dir(&dir);
        let col = YtCollection {
            browse_id: "MPREb_123".into(),
            title: "Random Access Memories".into(),
            subtitle: "Daft Punk".into(),
            art_uri: None,
            kind: "ALBUM".into(),
        };
        let pinned = store.toggle_pin(col.clone());
        assert_eq!(pinned.len(), 1);
        let unpinned = store.toggle_pin(col);
        assert!(unpinned.is_empty());

        let snap = store.record_play(&sample_track("Touch", 300_000));
        assert_eq!(snap.total_plays, 1);
        assert_eq!(snap.total_minutes, 5);
        assert_eq!(snap.streak_days, 1);
        let _ = fs::remove_dir_all(dir);
    }
}
