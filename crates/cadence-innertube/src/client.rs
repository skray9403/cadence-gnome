use crate::parser::{
    collect_objects, find_first_obj, hi_res_thumbnail, normalize_browse_id, parse_carousels,
    parse_panel_item, parse_responsive_collection, parse_responsive_song, runs_text, thumb_url,
    type_for_browse_id,
};
use cadence_core::{Track, YtCollection, YtCollectionDetail, YtShelf};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;
use tokio::sync::RwLock;

const ORIGIN: &str = "https://music.youtube.com";
const MUSIC_API: &str = "https://music.youtube.com/youtubei/v1";
const YT_API: &str = "https://youtubei.googleapis.com/youtubei/v1";
const SONGS_PARAMS: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D";

#[derive(Debug, Error)]
pub enum InnerTubeError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Stream unavailable for {0}")]
    StreamUnavailable(String),
}

#[derive(Debug, Clone, Copy)]
pub struct YouTubeClient {
    pub client_name: &'static str,
    pub client_id: &'static str,
    pub client_version: &'static str,
    pub user_agent: &'static str,
    pub device_make: Option<&'static str>,
    pub device_model: Option<&'static str>,
    pub os_name: Option<&'static str>,
    pub os_version: Option<&'static str>,
    pub android_sdk_version: Option<u32>,
}

impl YouTubeClient {
    pub const WEB_REMIX: Self = Self {
        client_name: "WEB_REMIX",
        client_id: "67",
        client_version: "1.20241211.01.00",
        user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        device_make: None,
        device_model: None,
        os_name: None,
        os_version: None,
        android_sdk_version: None,
    };

    pub const VISIONOS: Self = Self {
        client_name: "VISIONOS",
        client_id: "101",
        client_version: "0.1",
        user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15",
        device_make: Some("Apple"),
        device_model: Some("RealityDevice14,1"),
        os_name: Some("visionOS"),
        os_version: Some("1.3.21O771"),
        android_sdk_version: None,
    };

    pub const ANDROID_VR: Self = Self {
        client_name: "ANDROID_VR",
        client_id: "28",
        client_version: "1.62.27",
        user_agent: "com.google.android.apps.youtube.vr.oculus/1.62.27 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
        device_make: Some("Oculus"),
        device_model: Some("Quest 3"),
        os_name: Some("Android"),
        os_version: Some("12L"),
        android_sdk_version: Some(32),
    };

    pub fn context_json(&self, hl: &str, gl: &str, visitor_data: Option<&str>) -> Value {
        let mut client = serde_json::Map::new();
        client.insert("clientName".into(), json!(self.client_name));
        client.insert("clientVersion".into(), json!(self.client_version));
        client.insert("hl".into(), json!(hl));
        client.insert("gl".into(), json!(gl));
        if let Some(v) = visitor_data {
            client.insert("visitorData".into(), json!(v));
        }
        if let Some(v) = self.device_make {
            client.insert("deviceMake".into(), json!(v));
        }
        if let Some(v) = self.device_model {
            client.insert("deviceModel".into(), json!(v));
        }
        if let Some(v) = self.os_name {
            client.insert("osName".into(), json!(v));
        }
        if let Some(v) = self.os_version {
            client.insert("osVersion".into(), json!(v));
        }
        if let Some(v) = self.android_sdk_version {
            client.insert("androidSdkVersion".into(), json!(v));
        }
        json!({ "client": Value::Object(client) })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamInfo {
    pub url: String,
    pub mime_type: String,
    pub bitrate: u64,
    pub loudness_db: Option<f32>,
    pub codec_label: String,
}

#[derive(Debug, Clone, Default)]
pub struct SearchResults {
    pub songs: Vec<Track>,
    pub artists: Vec<YtCollection>,
    pub albums: Vec<YtCollection>,
    pub playlists: Vec<YtCollection>,
}

#[derive(Debug, Clone)]
pub struct BrowsePage {
    pub detail: YtCollectionDetail,
}

#[derive(Debug, Clone)]
pub struct AccountInfo {
    pub name: String,
    pub handle: Option<String>,
    pub photo_url: Option<String>,
}

#[derive(Clone)]
pub struct InnerTubeClient {
    http: Client,
    hl: String,
    gl: String,
    cookie: Arc<RwLock<Option<String>>>,
    visitor_data: Arc<RwLock<Option<String>>>,
}

impl Default for InnerTubeClient {
    fn default() -> Self {
        Self::new()
    }
}

impl InnerTubeClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
            .expect("reqwest client");
        Self {
            http,
            hl: "en".to_string(),
            gl: "US".to_string(),
            cookie: Arc::new(RwLock::new(None)),
            visitor_data: Arc::new(RwLock::new(None)),
        }
    }

    pub async fn set_cookie(&self, cookie: Option<String>) {
        let mut guard = self.cookie.write().await;
        *guard = cookie.filter(|c| !c.trim().is_empty());
    }

    async fn ensure_visitor_data(&self) -> Option<String> {
        if let Some(v) = self.visitor_data.read().await.clone() {
            return Some(v);
        }
        let body = json!({
            "context": YouTubeClient::WEB_REMIX.context_json(&self.hl, &self.gl, None)
        });
        let res: Value = self
            .http
            .post(format!("{MUSIC_API}/visitor_id"))
            .header("User-Agent", YouTubeClient::WEB_REMIX.user_agent)
            .header("Origin", ORIGIN)
            .header("Referer", format!("{ORIGIN}/"))
            .header("X-YouTube-Client-Name", YouTubeClient::WEB_REMIX.client_id)
            .header("X-YouTube-Client-Version", YouTubeClient::WEB_REMIX.client_version)
            .json(&body)
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;

        let raw = res
            .get("responseContext")
            .and_then(|c| c.get("visitorData"))
            .and_then(Value::as_str)?;
        let decoded = urlencoding::decode(raw).map(|c| c.into_owned()).unwrap_or_else(|_| raw.to_string());
        *self.visitor_data.write().await = Some(decoded.clone());
        Some(decoded)
    }

    async fn web_post(&self, endpoint: &str, mut payload: serde_json::Map<String, Value>) -> Result<Value, InnerTubeError> {
        let visitor = self.ensure_visitor_data().await;
        payload.insert(
            "context".into(),
            YouTubeClient::WEB_REMIX.context_json(&self.hl, &self.gl, visitor.as_deref()),
        );
        let mut req = self
            .http
            .post(format!("{MUSIC_API}/{endpoint}?prettyPrint=false"))
            .header("User-Agent", YouTubeClient::WEB_REMIX.user_agent)
            .header("Origin", ORIGIN)
            .header("Referer", format!("{ORIGIN}/"))
            .header("X-YouTube-Client-Name", YouTubeClient::WEB_REMIX.client_id)
            .header("X-YouTube-Client-Version", YouTubeClient::WEB_REMIX.client_version);

        if let Some(v) = visitor {
            req = req.header("X-Goog-Visitor-Id", v);
        }
        if let Some(cookie) = self.cookie.read().await.clone() {
            if let Some(sapisid) = parse_sapisid(&cookie) {
                req = req
                    .header("Cookie", cookie)
                    .header("Authorization", sapisid_hash(&sapisid))
                    .header("X-Goog-AuthUser", "0");
            }
        }
        let val = req.json(&Value::Object(payload)).send().await?.error_for_status()?.json::<Value>().await?;
        Ok(val)
    }

    pub async fn home(&self) -> Result<Vec<YtShelf>, InnerTubeError> {
        let mut body = serde_json::Map::new();
        body.insert("browseId".into(), json!("FEmusic_home"));
        let res = self.web_post("browse", body).await?;
        Ok(parse_carousels(&res))
    }

    pub async fn search_songs(&self, query: &str) -> Result<Vec<Track>, InnerTubeError> {
        let mut body = serde_json::Map::new();
        body.insert("query".into(), json!(query));
        body.insert("params".into(), json!(SONGS_PARAMS));
        let res = self.web_post("search", body).await?;
        let mut items = Vec::new();
        collect_objects(&res, "musicResponsiveListItemRenderer", &mut items);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for item in items {
            if let Some(t) = parse_responsive_song(item) {
                if let Some(vid) = &t.yt_video_id {
                    if seen.insert(vid.clone()) {
                        out.push(t);
                    }
                }
            }
        }
        Ok(out)
    }

    pub async fn search(&self, query: &str) -> Result<SearchResults, InnerTubeError> {
        let mut body = serde_json::Map::new();
        body.insert("query".into(), json!(query));
        let res = self.web_post("search", body).await?;
        let mut items = Vec::new();
        collect_objects(&res, "musicResponsiveListItemRenderer", &mut items);

        let mut results = SearchResults::default();
        let mut seen_songs = HashSet::new();
        let mut seen_cols = HashSet::new();

        for item in items {
            if let Some(song) = parse_responsive_song(item) {
                if let Some(vid) = &song.yt_video_id {
                    if seen_songs.insert(vid.clone()) {
                        results.songs.push(song);
                    }
                }
            } else if let Some(col) = parse_responsive_collection(item) {
                if seen_cols.insert(col.browse_id.clone()) {
                    match col.kind.as_str() {
                        "ARTIST" => results.artists.push(col),
                        "ALBUM" => results.albums.push(col),
                        _ => results.playlists.push(col),
                    }
                }
            }
        }
        Ok(results)
    }

    pub async fn browse(&self, browse_id_in: &str) -> Result<BrowsePage, InnerTubeError> {
        let browse_id = normalize_browse_id(browse_id_in);
        let mut body = serde_json::Map::new();
        body.insert("browseId".into(), json!(browse_id));
        let res = self.web_post("browse", body).await?;
        let kind = type_for_browse_id(&browse_id).to_string();

        let header = [
            "musicResponsiveHeaderRenderer",
            "musicDetailHeaderRenderer",
            "musicImmersiveHeaderRenderer",
            "musicVisualHeaderRenderer",
        ]
        .iter()
        .find_map(|k| find_first_obj(&res, k));

        let title = header
            .and_then(|h| h.get("title"))
            .map(runs_text)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Collection".to_string());
        let subtitle = header
            .and_then(|h| h.get("subtitle"))
            .map(runs_text)
            .unwrap_or_default();
        let meta = header
            .and_then(|h| h.get("secondSubtitle"))
            .map(runs_text)
            .filter(|s| !s.trim().is_empty());
        let page_thumb = header
            .map(|h| Value::Object(h.clone()))
            .and_then(|v| thumb_url(&v))
            .or_else(|| thumb_url(&res));

        let mut rows = Vec::new();
        collect_objects(&res, "musicResponsiveListItemRenderer", &mut rows);
        let mut seen = HashSet::new();
        let mut tracks = Vec::new();
        for row in rows {
            if let Some(mut t) = parse_responsive_song(row) {
                if let Some(vid) = &t.yt_video_id {
                    if seen.insert(vid.clone()) {
                        if t.art_uri.is_none() {
                            t.art_uri = page_thumb.clone();
                        }
                        if kind == "ALBUM" && t.album == "YouTube Music" {
                            t.album = title.clone();
                        }
                        tracks.push(t);
                    }
                }
            }
        }

        Ok(BrowsePage {
            detail: YtCollectionDetail {
                browse_id,
                title,
                subtitle,
                meta,
                art_uri: page_thumb,
                kind,
                tracks,
                albums: Vec::new(),
                motion_poster_url: None,
                upgraded_art_uri: None,
            },
        })
    }

    pub async fn radio(&self, video_id: &str) -> Result<Vec<Track>, InnerTubeError> {
        let mut body = serde_json::Map::new();
        body.insert("videoId".into(), json!(video_id));
        body.insert("playlistId".into(), json!(format!("RDAMVM{video_id}")));
        body.insert("isAudioOnly".into(), json!(true));
        body.insert("enablePersistentPlaylistPanel".into(), json!(true));
        body.insert("tunerSettingValue".into(), json!("AUTOMIX_SETTING_NORMAL"));
        let res = self.web_post("next", body).await?;
        let mut panels = Vec::new();
        collect_objects(&res, "playlistPanelVideoRenderer", &mut panels);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for p in panels {
            if let Some(t) = parse_panel_item(p) {
                if let Some(vid) = &t.yt_video_id {
                    if seen.insert(vid.clone()) {
                        out.push(t);
                    }
                }
            }
        }
        Ok(out)
    }

    pub async fn plain_lyrics(&self, video_id: &str) -> Result<Option<String>, InnerTubeError> {
        let mut next_body = serde_json::Map::new();
        next_body.insert("videoId".into(), json!(video_id));
        next_body.insert("isAudioOnly".into(), json!(true));
        let next = self.web_post("next", next_body).await?;
        let mut tabs = Vec::new();
        collect_objects(&next, "tabRenderer", &mut tabs);
        let lyrics_id = tabs.into_iter().find_map(|t| {
            let v = Value::Object(t.clone());
            find_first_obj(&v, "browseEndpoint")
                .and_then(|b| b.get("browseId"))
                .and_then(Value::as_str)
                .filter(|id| id.starts_with("MPLY"))
                .map(str::to_string)
        });
        let Some(browse_id) = lyrics_id else {
            return Ok(None);
        };
        let mut b = serde_json::Map::new();
        b.insert("browseId".into(), json!(browse_id));
        let res = self.web_post("browse", b).await?;
        let text = find_first_obj(&res, "musicDescriptionShelfRenderer")
            .and_then(|s| s.get("description"))
            .map(runs_text)
            .filter(|s| !s.trim().is_empty());
        Ok(text)
    }

    pub async fn account_info(&self) -> Result<Option<AccountInfo>, InnerTubeError> {
        let res = self.web_post("account/account_menu", serde_json::Map::new()).await?;
        let Some(header) = find_first_obj(&res, "activeAccountHeaderRenderer") else {
            return Ok(None);
        };
        let name = header.get("accountName").map(runs_text).unwrap_or_default();
        if name.trim().is_empty() {
            return Ok(None);
        }
        let handle = header
            .get("channelHandle")
            .map(runs_text)
            .filter(|s| !s.trim().is_empty());
        let photo_url = thumb_url(&Value::Object(header.clone())).map(|u| hi_res_thumbnail(&u, 256));
        Ok(Some(AccountInfo {
            name,
            handle,
            photo_url,
        }))
    }

    pub async fn resolve_stream(&self, video_id: &str) -> Result<StreamInfo, InnerTubeError> {
        if let Some(info) = self.resolve_once(video_id).await {
            return Ok(info);
        }
        *self.visitor_data.write().await = None;
        self.resolve_once(video_id)
            .await
            .ok_or_else(|| InnerTubeError::StreamUnavailable(video_id.to_string()))
    }

    async fn resolve_once(&self, video_id: &str) -> Option<StreamInfo> {
        let visitor = self.ensure_visitor_data().await;
        for client in [YouTubeClient::VISIONOS, YouTubeClient::ANDROID_VR] {
            let body = json!({
                "context": client.context_json(&self.hl, &self.gl, visitor.as_deref()),
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true,
            });
            let mut req = self
                .http
                .post(format!("{YT_API}/player?prettyPrint=false"))
                .header("User-Agent", client.user_agent)
                .header("X-YouTube-Client-Name", client.client_id)
                .header("X-YouTube-Client-Version", client.client_version);
            if let Some(ref v) = visitor {
                req = req.header("X-Goog-Visitor-Id", v);
            }
            let Ok(resp) = req.json(&body).send().await else {
                continue;
            };
            let Ok(res) = resp.json::<Value>().await else {
                continue;
            };
            if res
                .get("playabilityStatus")
                .and_then(|p| p.get("status"))
                .and_then(Value::as_str)
                != Some("OK")
            {
                continue;
            }
            let loudness_db = res
                .get("playerConfig")
                .and_then(|p| p.get("audioConfig"))
                .and_then(|a| a.get("loudnessDb"))
                .and_then(Value::as_f64)
                .map(|v| v as f32);

            let formats = res
                .get("streamingData")
                .and_then(|s| s.get("adaptiveFormats"))
                .and_then(Value::as_array)?;

            let audio_formats: Vec<&Value> = formats
                .iter()
                .filter(|f| {
                    f.get("mimeType")
                        .and_then(Value::as_str)
                        .map(|m| m.starts_with("audio/"))
                        .unwrap_or(false)
                        && f.get("url").and_then(Value::as_str).is_some()
                })
                .collect();

            // Prefer MP4/AAC-LC (natively decoded in pure Rust by Symphonia), fallback to any audio stream
            let best = audio_formats
                .iter()
                .copied()
                .filter(|f| {
                    f.get("mimeType")
                        .and_then(Value::as_str)
                        .map(|m| m.starts_with("audio/mp4"))
                        .unwrap_or(false)
                })
                .max_by_key(|f| f.get("bitrate").and_then(Value::as_u64).unwrap_or(0))
                .or_else(|| {
                    audio_formats
                        .iter()
                        .copied()
                        .max_by_key(|f| f.get("bitrate").and_then(Value::as_u64).unwrap_or(0))
                });

            if let Some(fmt) = best {
                let url = fmt.get("url")?.as_str()?.to_string();
                let mime_type = fmt.get("mimeType")?.as_str()?.to_string();
                let bitrate = fmt.get("bitrate").and_then(Value::as_u64).unwrap_or(128_000);
                let codec_label = if mime_type.contains("opus") {
                    format!("Opus · {} kbps", bitrate / 1000)
                } else {
                    format!("AAC · {} kbps", bitrate / 1000)
                };
                return Some(StreamInfo {
                    url,
                    mime_type,
                    bitrate,
                    loudness_db,
                    codec_label,
                });
            }
        }
        None
    }
}

pub fn parse_sapisid(cookie: &str) -> Option<String> {
    cookie.split(';').find_map(|part| {
        let (k, v) = part.trim().split_once('=')?;
        if matches!(k.trim(), "SAPISID" | "__Secure-3PAPISID") {
            Some(v.trim().to_string())
        } else {
            None
        }
    })
}

pub fn sapisid_hash(sapisid: &str) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut hasher = Sha1::new();
    hasher.update(format!("{ts} {sapisid} {ORIGIN}").as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("SAPISIDHASH {ts}_{digest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_sapisid_and_builds_hash() {
        let cookie = "VISITOR=1; SAPISID=abc123/xyz; SID=foo";
        let sid = parse_sapisid(cookie).unwrap();
        assert_eq!(sid, "abc123/xyz");
        let auth = sapisid_hash(&sid);
        assert!(auth.starts_with("SAPISIDHASH "));
        assert_eq!(auth.split('_').nth(1).unwrap().len(), 40);
    }
}
