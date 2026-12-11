use cadence_core::{Track, YtCollection};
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

    fn primary_artist(artist: &str) -> String {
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
