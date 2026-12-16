use cadence_core::{Track, YtCollection, YtCollectionDetail, stable_track_id};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

#[derive(Debug, Clone)]
pub struct AppleMusicMatch {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork_url: Option<String>,
    pub duration_ms: u64,
    pub album_url: Option<String>,
    pub motion_poster_url: Option<String>,
}

#[derive(Clone)]
pub struct AppleMusicMatcher {
    http: Client,
    cache_file: PathBuf,
    disk_cache: Arc<RwLock<HashMap<String, String>>>,
    missed_keys: Arc<RwLock<HashSet<String>>>,
}

impl AppleMusicMatcher {
    pub fn xdg_default() -> Self {
        let dir = dirs::cache_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cadence-music");
        Self::at_file(dir.join("apple_art_cache_v2.json"))
    }

    pub fn at_file(path: impl AsRef<Path>) -> Self {
        let cache_file = path.as_ref().to_path_buf();
        let initial: HashMap<String, String> = fs::read_to_string(&cache_file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let http = Client::builder()
            .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) AppleWebKit/605.1.15 Safari/605.1.15")
            .timeout(std::time::Duration::from_secs(8))
            .build()
            .expect("apple matcher http client");
        Self {
            http,
            cache_file,
            disk_cache: Arc::new(RwLock::new(initial)),
            missed_keys: Arc::new(RwLock::new(HashSet::new())),
        }
    }

    pub fn clean_title(raw: &str) -> String {
        static NOISE_RE: OnceLock<Regex> = OnceLock::new();
        static PIPE_RE: OnceLock<Regex> = OnceLock::new();
        static DASH_TAIL_RE: OnceLock<Regex> = OnceLock::new();
        static SPACE_RE: OnceLock<Regex> = OnceLock::new();

        let noise = NOISE_RE.get_or_init(|| {
            Regex::new(r"(?i)\s*[\(\[](official\s*(music\s*)?video|official\s*audio|lyric\s*video|lyrics|audio|hd|4k|hq|visualizer|full\s*song|full\s*video|video\s*song|explicit|clean)[^\)\]]*[\)\]]").unwrap()
        });
        let pipe = PIPE_RE.get_or_init(|| Regex::new(r"\s*\|.*$").unwrap());
        let dash = DASH_TAIL_RE.get_or_init(|| {
            Regex::new(r"(?i)\s+-\s+(coke\s+studio|t-series|sony\s+music|zee\s+music|vevo|official).*$").unwrap()
        });
        let space = SPACE_RE.get_or_init(|| Regex::new(r"\s+").unwrap());

        let step1 = noise.replace_all(raw, "");
        let step2 = pipe.replace_all(&step1, "");
        let step3 = dash.replace_all(&step2, "");
        let step4 = space.replace_all(&step3, " ");
        let trimmed = step4.trim();
        if trimmed.is_empty() {
            raw.trim().to_string()
        } else {
            trimmed.to_string()
        }
    }

    pub fn canonical_title(raw: &str) -> String {
        static EDITION_RE: OnceLock<Regex> = OnceLock::new();
        static DASH_ED_RE: OnceLock<Regex> = OnceLock::new();
        static SPACE_RE: OnceLock<Regex> = OnceLock::new();

        let ed = EDITION_RE.get_or_init(|| {
            Regex::new(r#"(?i)\s*(?:[\(\[]\s*(?:\d{4}\s+)?(?:re)?mix(?:ed)?(?:\s*&\s*remaster(?:ed)?)?|[\(\[]\s*(?:\d{4}\s+)?remaster(?:ed)?(?:\s+\d{4})?|[\(\[]\s*(?:super\s+)?deluxe(?:\s+edition)?|[\(\[]\s*expanded(?:\s+edition)?|[\(\[]\s*anniversary(?:\s+edition)?|[\(\[]\s*from\s+"[^"]+")[^\)\]]*[\)\]]"#).unwrap()
        });
        let dash = DASH_ED_RE.get_or_init(|| {
            Regex::new(r"(?i)\s+-\s+(?:\d{4}\s+)?(?:remaster(?:ed)?|mix|deluxe|anniversary|mono|stereo).*$").unwrap()
        });
        let space = SPACE_RE.get_or_init(|| Regex::new(r"\s+").unwrap());

        let cleaned = Self::clean_title(raw);
        let s1 = ed.replace_all(&cleaned, "");
        let s2 = dash.replace_all(&s1, "");
        let s3 = space.replace_all(&s2, " ");
        let trimmed = s3.trim();
        if trimmed.is_empty() {
            cleaned
        } else {
            trimmed.to_string()
        }
    }

    pub fn primary_artist(artist: &str) -> String {
        artist
            .split([',', '&'])
            .next()
            .unwrap_or(artist)
            .split("feat.")
            .next()
            .unwrap_or(artist)
            .split("ft.")
            .next()
            .unwrap_or(artist)
            .trim()
            .to_string()
    }

    fn cache_key(title: &str, artist: &str) -> String {
        format!(
            "{}|{}",
            Self::clean_title(title).to_lowercase(),
            Self::primary_artist(artist).to_lowercase()
        )
    }

    pub fn cached_artwork_url(&self, title: &str, artist: &str, yt_video_id: Option<&str>) -> Option<String> {
        let map = self.disk_cache.read().ok()?;
        if let Some(vid) = yt_video_id {
            if let Some(u) = map.get(&format!("yt:{vid}")) {
                return Some(u.clone());
            }
        }
        map.get(&Self::cache_key(title, artist)).cloned()
    }

    pub async fn resolve_artwork_only(&self, track: &Track) -> Option<String> {
        if let Some(hit) = self.cached_artwork_url(&track.title, &track.artist, track.yt_video_id.as_deref()) {
            return Some(hit);
        }
        let key = Self::cache_key(&track.title, &track.artist);
        if self.missed_keys.read().ok()?.contains(&key) {
            return None;
        }

        let canon = Self::canonical_title(&track.title);
        let primary_artist = Self::primary_artist(&track.artist);
        let query = format!("{canon} {primary_artist}").trim().to_string();
        if query.is_empty() {
            return None;
        }

        let url = format!(
            "https://itunes.apple.com/search?term={}&media=music&entity=song&limit=6",
            urlencoding::encode(&query)
        );
        let res: Value = self.http.get(&url).send().await.ok()?.json().await.ok()?;
        let results = res.get("results")?.as_array()?;

        const PENALTIES: &[&str] = &[
            "super deluxe",
            "deluxe",
            "expanded",
            "anniversary",
            "special edition",
            "bonus",
            "remix",
            "live",
            "karaoke",
            "tribute",
            "instrumental",
        ];

        let cl = canon.to_lowercase();
        let pl = primary_artist.to_lowercase();
        let mut best_score = 0i32;
        let mut best_art: Option<String> = None;

        for item in results {
            let t_name = item.get("trackName").and_then(Value::as_str).unwrap_or("").trim();
            let a_name = item.get("artistName").and_then(Value::as_str).unwrap_or("").trim();
            let alb_name = item.get("collectionName").and_then(Value::as_str).unwrap_or("").trim();
            if t_name.is_empty() || a_name.is_empty() {
                continue;
            }
            let mut score = 0i32;
            let tl = t_name.to_lowercase();
            let t_canon = Self::canonical_title(t_name).to_lowercase();
            if tl == cl || t_canon == cl {
                score += 62;
            } else if tl.contains(&cl) || cl.contains(&tl) {
                score += 40;
            }
            let al = a_name.to_lowercase();
            if !pl.is_empty() {
                if al == pl {
                    score += 45;
                } else if al.contains(&pl) || pl.contains(&al) {
                    score += 28;
                }
            }
            let alb_l = alb_name.to_lowercase();
            if PENALTIES.iter().any(|tag| alb_l.contains(tag) || tl.contains(tag)) {
                score -= 16;
            }
            if score > best_score {
                best_score = score;
                best_art = item
                    .get("artworkUrl100")
                    .and_then(Value::as_str)
                    .map(|u| u.replace("100x100bb", "1200x1200bb").replace("100x100", "1200x1200"));
            }
        }

        if best_score >= 50 {
            if let Some(art) = best_art {
                self.save_to_disk(&key, track.yt_video_id.as_deref(), &art);
                return Some(art);
            }
        }

        if let Ok(mut missed) = self.missed_keys.write() {
            missed.insert(key);
        }
        None
    }

    pub async fn search_editorial_playlists(&self, query: &str) -> Vec<YtCollection> {
        let q = query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        let url = format!(
            "https://itunes.apple.com/search?term={}&media=music&entity=album&limit=8",
            urlencoding::encode(q)
        );
        let Ok(resp) = self.http.get(&url).send().await else {
            return Vec::new();
        };
        let Ok(val) = resp.json::<Value>().await else {
            return Vec::new();
        };
        let Some(arr) = val.get("results").and_then(Value::as_array) else {
            return Vec::new();
        };
        arr.iter()
            .filter_map(|item| {
                let id = item.get("collectionId")?.as_i64()?;
                let title = item.get("collectionName")?.as_str()?.to_string();
                let artist = item.get("artistName")?.as_str().unwrap_or("Apple Music").to_string();
                let art = item
                    .get("artworkUrl100")
                    .and_then(Value::as_str)
                    .map(|u| u.replace("100x100bb", "1200x1200bb"));
                Some(YtCollection {
                    browse_id: format!("apple:album:{id}"),
                    title,
                    subtitle: format!("Apple Music · {artist}"),
                    art_uri: art,
                    kind: "ALBUM".to_string(),
                })
            })
            .collect()
    }

    pub async fn search_songs(&self, query: &str) -> Vec<Track> {
        let q = query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        let url = format!(
            "https://itunes.apple.com/search?term={}&media=music&entity=song&limit=12",
            urlencoding::encode(q)
        );
        let Ok(resp) = self.http.get(&url).send().await else {
            return Vec::new();
        };
        let Ok(val) = resp.json::<Value>().await else {
            return Vec::new();
        };
        let Some(arr) = val.get("results").and_then(Value::as_array) else {
            return Vec::new();
        };
        arr.iter()
            .filter_map(|item| {
                let track_id = item.get("trackId")?.as_i64()?;
                let title = item.get("trackName")?.as_str()?.trim().to_string();
                let artist = item.get("artistName")?.as_str().unwrap_or("Unknown Artist").trim().to_string();
                let album = item.get("collectionName").and_then(Value::as_str).unwrap_or("Single").trim().to_string();
                let duration_ms = item.get("trackTimeMillis").and_then(Value::as_u64).unwrap_or(0);
                let art = item
                    .get("artworkUrl100")
                    .and_then(Value::as_str)
                    .map(|u| u.replace("100x100bb", "1200x1200bb").replace("100x100", "1200x1200"));
                Some(Track {
                    id: stable_track_id(&format!("apple:song:{track_id}")),
                    title,
                    artist: artist.clone(),
                    album: album.clone(),
                    album_id: stable_track_id(&format!("apple:album:{album}::{artist}")),
                    duration_ms,
                    content_uri: None,
                    art_uri: art,
                    palette_key: "apple".to_string(),
                    codec_label: "Apple Music".to_string(),
                    is_lossless: false,
                    lyrics: Vec::new(),
                    yt_video_id: None,
                    synced_lyrics: Vec::new(),
                    motion_poster_url: None,
                })
            })
            .collect()
    }

    pub async fn fetch_web_developer_token(&self) -> Result<String, String> {
        let html = self
            .http
            .get("https://music.apple.com/us/browse")
            .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/126.0 Safari/537.36")
            .send()
            .await
            .map_err(|e| format!("Apple Music web fetch failed: {e}"))?
            .text()
            .await
            .map_err(|e| e.to_string())?;

        let js_re = Regex::new(r#"(?i)src="(/assets/index[~a-zA-Z0-9._-]+\.js)""#).map_err(|e| e.to_string())?;
        let js_path = js_re
            .captures(&html)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| "Could not locate Apple Music web bundle".to_string())?;

        let js = self
            .http
            .get(format!("https://music.apple.com{js_path}"))
            .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/126.0 Safari/537.36")
            .send()
            .await
            .map_err(|e| format!("Apple Music JS fetch failed: {e}"))?
            .text()
            .await
            .map_err(|e| e.to_string())?;

        let jwt_re = Regex::new(r#"eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6[A-Za-z0-9_-]*\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+"#).ok();
        let fallback_re = Regex::new(r#"eyJhbGciOiJFUzI1Ni[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+"#).map_err(|e| e.to_string())?;
        let token = jwt_re
            .and_then(|r| r.find(&js).map(|m| m.as_str().to_string()))
            .or_else(|| fallback_re.find(&js).map(|m| m.as_str().to_string()))
            .ok_or_else(|| "Could not extract Apple Music web developer token".to_string())?;
        Ok(token)
    }

    pub async fn sync_personal_playlists(
        &self,
        media_user_token: &str,
        dev_token_override: Option<&str>,
    ) -> Result<Vec<YtCollection>, String> {
        let mut_tok = media_user_token.trim();
        if mut_tok.is_empty() {
            return Err("Paste your Apple Media-User-Token first".to_string());
        }
        let dev_token = match dev_token_override.map(str::trim).filter(|s| !s.is_empty()) {
            Some(t) => t.to_string(),
            None => self.fetch_web_developer_token().await?,
        };
        let resp = self
            .http
            .get("https://amp-api.music.apple.com/v1/me/library/playlists?limit=50")
            .header("Authorization", format!("Bearer {dev_token}"))
            .header("Music-User-Token", mut_tok)
            .header("Origin", "https://music.apple.com")
            .header("Referer", "https://music.apple.com/")
            .send()
            .await
            .map_err(|e| format!("Apple Music API request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Apple Music rejected token (HTTP {})", resp.status()));
        }
        let val: Value = resp.json().await.map_err(|e| e.to_string())?;
        let arr = val.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
        let playlists = arr
            .iter()
            .filter_map(|item| {
                let id = item.get("id")?.as_str()?;
                let attrs = item.get("attributes")?;
                let title = attrs.get("name")?.as_str()?.to_string();
                let desc = attrs
                    .get("description")
                    .and_then(|d| d.get("standard"))
                    .and_then(Value::as_str)
                    .unwrap_or("Apple Music Library");
                let art = attrs
                    .get("artwork")
                    .and_then(|a| a.get("url"))
                    .and_then(Value::as_str)
                    .map(|u| u.replace("{w}", "600").replace("{h}", "600"));
                Some(YtCollection {
                    browse_id: format!("apple:library:playlist:{id}"),
                    title,
                    subtitle: format!("Apple Music · {desc}"),
                    art_uri: art,
                    kind: "PLAYLIST".to_string(),
                })
            })
            .collect();
        Ok(playlists)
    }

    pub async fn fetch_collection_detail(
        &self,
        browse_id: &str,
        media_user_token: Option<&str>,
        dev_token_override: Option<&str>,
    ) -> Result<YtCollectionDetail, String> {
        if let Some(album_id) = browse_id.strip_prefix("apple:album:") {
            let url = format!("https://itunes.apple.com/lookup?id={album_id}&entity=song");
            let val: Value = self
                .http
                .get(&url)
                .send()
                .await
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            let results = val
                .get("results")
                .and_then(Value::as_array)
                .ok_or_else(|| "Empty Apple Music album lookup".to_string())?;
            let mut title = "Apple Music Album".to_string();
            let mut artist = "Apple Music".to_string();
            let mut art_uri = None;
            let mut tracks = Vec::new();
            for item in results {
                let wrapper = item.get("wrapperType").and_then(Value::as_str).unwrap_or("");
                if wrapper == "collection" {
                    if let Some(t) = item.get("collectionName").and_then(Value::as_str) {
                        title = t.to_string();
                    }
                    if let Some(a) = item.get("artistName").and_then(Value::as_str) {
                        artist = a.to_string();
                    }
                    art_uri = item
                        .get("artworkUrl100")
                        .and_then(Value::as_str)
                        .map(|u| u.replace("100x100bb", "1200x1200bb"));
                } else if wrapper == "track" {
                    let tid = item.get("trackId").and_then(Value::as_i64).unwrap_or(0);
                    let t_name = item.get("trackName").and_then(Value::as_str).unwrap_or("Untitled").to_string();
                    let a_name = item.get("artistName").and_then(Value::as_str).unwrap_or(&artist).to_string();
                    let dur = item.get("trackTimeMillis").and_then(Value::as_u64).unwrap_or(0);
                    let t_art = item
                        .get("artworkUrl100")
                        .and_then(Value::as_str)
                        .map(|u| u.replace("100x100bb", "1200x1200bb"))
                        .or_else(|| art_uri.clone());
                    tracks.push(Track {
                        id: stable_track_id(&format!("apple:song:{tid}:{t_name}")),
                        title: t_name,
                        artist: a_name,
                        album: title.clone(),
                        album_id: stable_track_id(browse_id),
                        duration_ms: dur,
                        content_uri: None,
                        art_uri: t_art,
                        palette_key: "apple".to_string(),
                        codec_label: "Apple Music".to_string(),
                        is_lossless: false,
                        lyrics: Vec::new(),
                        yt_video_id: None,
                        synced_lyrics: Vec::new(),
                        motion_poster_url: None,
                    });
                }
            }
            return Ok(YtCollectionDetail {
                browse_id: browse_id.to_string(),
                title,
                subtitle: format!("Apple Music · {artist}"),
                meta: Some(format!("{} tracks", tracks.len())),
                art_uri: art_uri.clone(),
                kind: "ALBUM".to_string(),
                tracks,
                albums: Vec::new(),
                motion_poster_url: None,
                upgraded_art_uri: art_uri,
            });
        }

        if let Some(pl_id) = browse_id.strip_prefix("apple:library:playlist:") {
            let mut_tok = media_user_token
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Apple Media-User-Token required to open personal playlist".to_string())?;
            let dev_token = match dev_token_override.map(str::trim).filter(|s| !s.is_empty()) {
                Some(t) => t.to_string(),
                None => self.fetch_web_developer_token().await?,
            };
            let url = format!("https://amp-api.music.apple.com/v1/me/library/playlists/{pl_id}/tracks?limit=100");
            let resp = self
                .http
                .get(&url)
                .header("Authorization", format!("Bearer {dev_token}"))
                .header("Music-User-Token", mut_tok)
                .header("Origin", "https://music.apple.com")
                .header("Referer", "https://music.apple.com/")
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("Apple Music playlist fetch failed (HTTP {})", resp.status()));
            }
            let val: Value = resp.json().await.map_err(|e| e.to_string())?;
            let arr = val.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut tracks = Vec::new();
            for item in &arr {
                let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                let Some(attrs) = item.get("attributes") else { continue };
                let title = attrs.get("name").and_then(Value::as_str).unwrap_or("Untitled").to_string();
                let artist = attrs.get("artistName").and_then(Value::as_str).unwrap_or("Unknown").to_string();
                let album = attrs.get("albumName").and_then(Value::as_str).unwrap_or("Apple Music").to_string();
                let dur = attrs.get("durationInMillis").and_then(Value::as_u64).unwrap_or(0);
                let art = attrs
                    .get("artwork")
                    .and_then(|a| a.get("url"))
                    .and_then(Value::as_str)
                    .map(|u| u.replace("{w}", "1200").replace("{h}", "1200"));
                tracks.push(Track {
                    id: stable_track_id(&format!("apple:lib:{id}:{title}")),
                    title,
                    artist,
                    album,
                    album_id: stable_track_id(browse_id),
                    duration_ms: dur,
                    content_uri: None,
                    art_uri: art,
                    palette_key: "apple".to_string(),
                    codec_label: "Apple Music".to_string(),
                    is_lossless: false,
                    lyrics: Vec::new(),
                    yt_video_id: None,
                    synced_lyrics: Vec::new(),
                    motion_poster_url: None,
                });
            }
            return Ok(YtCollectionDetail {
                browse_id: browse_id.to_string(),
                title: "Apple Music Playlist".to_string(),
                subtitle: format!("Synced · {} tracks", tracks.len()),
                meta: None,
                art_uri: tracks.first().and_then(|t| t.art_uri.clone()),
                kind: "PLAYLIST".to_string(),
                tracks,
                albums: Vec::new(),
                motion_poster_url: None,
                upgraded_art_uri: None,
            });
        }

        Err(format!("Unsupported Apple collection ID: {browse_id}"))
    }

    fn save_to_disk(&self, key: &str, yt_video_id: Option<&str>, art_url: &str) {
        let Ok(mut map) = self.disk_cache.write() else {
            return;
        };
        map.insert(key.to_string(), art_url.to_string());
        if let Some(vid) = yt_video_id {
            map.insert(format!("yt:{vid}"), art_url.to_string());
        }
        if let Some(parent) = self.cache_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(body) = serde_json::to_string(&*map) {
            let tmp = self.cache_file.with_extension("json.tmp");
            if fs::write(&tmp, body).is_ok() {
                let _ = fs::rename(tmp, &self.cache_file);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_and_canonicalizes_youtube_titles() {
        assert_eq!(
            AppleMusicMatcher::clean_title("Blinding Lights (Official Music Video) | VEVO"),
            "Blinding Lights"
        );
        assert_eq!(
            AppleMusicMatcher::canonical_title("Bohemian Rhapsody (2011 Remaster) [Official Audio]"),
            "Bohemian Rhapsody"
        );
    }
}
