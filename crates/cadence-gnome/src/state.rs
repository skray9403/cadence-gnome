#![allow(dead_code)]

use cadence_apple::AppleMusicMatcher;
use cadence_core::{
    AppThemeMode, CadenceExtrasStore, CadencePreferences, CleanStudioGuard, DownloadManager,
    LibraryFilter, LocalLibraryScanner, PlayerUiState, PlaylistImporter, PreferencesRepository,
    RepeatMode, Track, YtCollection, YtCollectionDetail,
};
use cadence_dsp::{AutoEqParser, CadenceDspConfig};
use cadence_innertube::InnerTubeClient;
use cadence_lyrics::{LyricsDocument, LyricsRepository};
use cadence_nectar::{NectarLinkService, NectarLinkUiState, NectarPeer};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// Shared application state and async controller mirroring Android Cadence's `PlayerViewModel`.
#[derive(Clone)]
pub struct AppController {
    pub runtime: Arc<tokio::runtime::Runtime>,
    pub http: reqwest::Client,
    pub prefs_repo: PreferencesRepository,
    pub extras: CadenceExtrasStore,
    pub downloads: DownloadManager,
    pub innertube: InnerTubeClient,
    pub apple: AppleMusicMatcher,
    pub lyrics_repo: LyricsRepository,
    pub nectar: NectarLinkService,
    pub ui_state: Arc<RwLock<PlayerUiState>>,
    pub dsp_config: Arc<RwLock<CadenceDspConfig>>,
    pub lyrics_doc: Arc<RwLock<Option<LyricsDocument>>>,
    pub nectar_state: Arc<RwLock<NectarLinkUiState>>,
}

impl AppController {
    pub fn new() -> Self {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("tokio runtime"),
        );
        let prefs_repo = PreferencesRepository::xdg_default();
        let prefs = prefs_repo.load();
        let extras = CadenceExtrasStore::xdg_default();
        let downloads = DownloadManager::xdg_default();
        let http = reqwest::Client::new();
        let innertube = InnerTubeClient::new();
        let apple = AppleMusicMatcher::xdg_default();
        let lyrics_repo = LyricsRepository::xdg_default();

        let hostname = std::fs::read_to_string("/etc/hostname")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Fedora GNOME".to_string());
        let nectar = NectarLinkService::new(hostname.clone());

        let dsp = CadenceDspConfig::deserialize(&prefs.dsp_config_json).unwrap_or_default();
        let mut ui = PlayerUiState::default();
        ui.preferences = prefs.clone();
        ui.favorite_ids = extras.load_favorites();
        ui.pinned_collections = extras.load_pins();
        ui.listening_stats = extras.load_stats();
        ui.downloaded_tracks = downloads.load_downloaded_tracks();
        ui.playback_speed = 1.0;
        ui.playback_pitch = 1.0;
        ui.sleep_timer_mode = "Off".to_string();
        ui.show_pronunciation = true;

        if !prefs.yt_cookie.trim().is_empty() {
            let it = innertube.clone();
            let cookie = prefs.yt_cookie.clone();
            runtime.spawn(async move {
                it.set_cookie(Some(cookie)).await;
            });
        }

        let nectar_ui = NectarLinkUiState {
            device_name: hostname,
            ..Default::default()
        };

        Self {
            runtime,
            http,
            prefs_repo,
            extras,
            downloads,
            innertube,
            apple,
            lyrics_repo,
            nectar,
            ui_state: Arc::new(RwLock::new(ui)),
            dsp_config: Arc::new(RwLock::new(dsp)),
            lyrics_doc: Arc::new(RwLock::new(None)),
            nectar_state: Arc::new(RwLock::new(nectar_ui)),
        }
    }

    pub fn scan_local_library(&self) -> (usize, usize) {
        let prefs = self.prefs_repo.load();
        let mut roots: Vec<PathBuf> = prefs.local_music_dirs.iter().map(PathBuf::from).collect();
        if roots.is_empty() {
            roots = LocalLibraryScanner::default_music_dirs();
        }
        let (tracks, albums) = LocalLibraryScanner::scan_dirs(&roots);
        let counts = (tracks.len(), albums.len());
        if let Ok(mut st) = self.ui_state.write() {
            st.tracks = tracks;
            st.albums = albums;
            st.is_scanning = false;
        }
        counts
    }

    pub fn set_filter(&self, filter: LibraryFilter) {
        if let Ok(mut st) = self.ui_state.write() {
            st.active_filter = filter;
        }
    }

    pub fn toggle_favorite(&self, track_id: i64) {
        let favs = self.extras.toggle_favorite(track_id);
        if let Ok(mut st) = self.ui_state.write() {
            st.favorite_ids = favs;
        }
    }

    pub fn toggle_pin(&self, col: YtCollection) {
        let pins = self.extras.toggle_pin(col);
        if let Ok(mut st) = self.ui_state.write() {
            st.pinned_collections = pins;
        }
    }

    pub fn toggle_shuffle(&self) -> bool {
        if let Ok(mut st) = self.ui_state.write() {
            st.is_shuffle_enabled = !st.is_shuffle_enabled;
            return st.is_shuffle_enabled;
        }
        false
    }

    pub fn cycle_repeat(&self) -> RepeatMode {
        if let Ok(mut st) = self.ui_state.write() {
            st.repeat_mode = st.repeat_mode.next();
            return st.repeat_mode;
        }
        RepeatMode::Off
    }

    pub fn update_preferences(&self, mutate: impl FnOnce(&mut CadencePreferences)) -> CadencePreferences {
        let updated = self.prefs_repo.update(mutate).unwrap_or_default();
        if let Ok(mut st) = self.ui_state.write() {
            st.preferences = updated.clone();
        }
        let it = self.innertube.clone();
        let cookie = updated.yt_cookie.clone();
        self.runtime.spawn(async move {
            it.set_cookie(if cookie.trim().is_empty() { None } else { Some(cookie) }).await;
        });
        updated
    }

    pub fn set_theme_mode(&self, mode: AppThemeMode) {
        let _ = self.update_preferences(|p| p.theme_mode = mode);
    }

    pub fn update_dsp(&self, mutate: impl FnOnce(&mut CadenceDspConfig)) -> CadenceDspConfig {
        let mut cfg = self.dsp_config.read().map(|c| c.clone()).unwrap_or_default();
        mutate(&mut cfg);
        if let Ok(mut guard) = self.dsp_config.write() {
            *guard = cfg.clone();
        }
        let json = cfg.serialize();
        let _ = self.update_preferences(|p| p.dsp_config_json = json);
        cfg
    }

    pub fn import_autoeq_text(&self, raw: &str, fallback_name: &str) -> Result<String, String> {
        let parsed = AutoEqParser::parse(raw, fallback_name)
            .ok_or_else(|| "No valid EqualizerAPO / AutoEQ filter lines found".to_string())?;
        let name = parsed.name.clone();
        self.update_dsp(|cfg| {
            cfg.enabled = true;
            cfg.peq_profile_name = Some(parsed.name);
            cfg.peq_preamp_db = parsed.preamp_db;
            cfg.peq_filters = parsed.filters;
        });
        Ok(name)
    }

    pub async fn refresh_yt_home(&self) -> Result<(), String> {
        let shelves = self.innertube.home().await.map_err(|e| e.to_string())?;
        let clean_guard = self
            .ui_state
            .read()
            .map(|s| s.preferences.clean_studio_guard)
            .unwrap_or(true);
        let mut quick_picks = Vec::new();
        for s in &shelves {
            for t in &s.tracks {
                quick_picks.push(t.clone());
            }
        }
        let quick_picks = CleanStudioGuard::filter_if_enabled(quick_picks, clean_guard);
        if let Ok(mut st) = self.ui_state.write() {
            st.yt_home_shelves = shelves;
            st.yt_home_tracks = quick_picks;
            st.is_loading_yt_home = false;
        }
        Ok(())
    }

    pub async fn search_catalog(&self, query: &str) -> Result<(), String> {
        let (yt_res, apple_songs, apple_playlists) = tokio::join!(
            self.innertube.search(query),
            self.apple.search_songs(query),
            self.apple.search_editorial_playlists(query)
        );
        let yt = yt_res.map_err(|e| e.to_string())?;
        let clean_guard = self
            .ui_state
            .read()
            .map(|s| s.preferences.clean_studio_guard)
            .unwrap_or(true);
        let yt_songs = CleanStudioGuard::filter_if_enabled(yt.songs, clean_guard);

        // Merge Apple Music + YouTube Music with (clean_title, primary_artist) dedup (Apple wins metadata/art)
        let mut merged_songs: Vec<Track> = Vec::new();
        let mut key_to_idx: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for mut a_track in apple_songs {
            let key = format!(
                "{}|{}",
                AppleMusicMatcher::clean_title(&a_track.title).to_lowercase(),
                AppleMusicMatcher::primary_artist(&a_track.artist).to_lowercase()
            );
            if let Some(yt_match) = yt_songs.iter().find(|y| {
                format!(
                    "{}|{}",
                    AppleMusicMatcher::clean_title(&y.title).to_lowercase(),
                    AppleMusicMatcher::primary_artist(&y.artist).to_lowercase()
                ) == key
            }) {
                a_track.yt_video_id = yt_match.yt_video_id.clone();
            }
            if !key_to_idx.contains_key(&key) {
                key_to_idx.insert(key, merged_songs.len());
                merged_songs.push(a_track);
            }
        }
        for y_track in yt_songs {
            let key = format!(
                "{}|{}",
                AppleMusicMatcher::clean_title(&y_track.title).to_lowercase(),
                AppleMusicMatcher::primary_artist(&y_track.artist).to_lowercase()
            );
            if !key_to_idx.contains_key(&key) {
                key_to_idx.insert(key, merged_songs.len());
                merged_songs.push(y_track);
            }
        }

        if let Ok(mut st) = self.ui_state.write() {
            st.search_query = query.to_string();
            st.yt_search_results = merged_songs;
            st.yt_search_artists = yt.artists;
            st.yt_search_albums = yt.albums;
            st.apple_search_playlists = apple_playlists;
            st.is_searching_yt = false;
        }
        Ok(())
    }

    pub async fn open_yt_collection(&self, browse_id: &str) -> Result<YtCollectionDetail, String> {
        let page = self.innertube.browse(browse_id).await.map_err(|e| e.to_string())?;
        if let Ok(mut st) = self.ui_state.write() {
            st.active_yt_collection = Some(page.detail.clone());
            st.is_loading_yt_browse = false;
        }
        Ok(page.detail)
    }

    pub async fn open_collection(&self, col: &YtCollection) -> Result<YtCollectionDetail, String> {
        if col.browse_id.starts_with("apple:") {
            let prefs = self.prefs_repo.load();
            let mut detail = self
                .apple
                .fetch_collection_detail(
                    &col.browse_id,
                    Some(&prefs.apple_music_token),
                    Some(&prefs.apple_developer_token),
                )
                .await?;
            if detail.title == "Apple Music Playlist" && !col.title.is_empty() {
                detail.title = col.title.clone();
            }
            if let Ok(mut st) = self.ui_state.write() {
                st.active_yt_collection = Some(detail.clone());
            }
            return Ok(detail);
        }
        if let Some(pl_id) = col.browse_id.strip_prefix("spotify:playlist:") {
            let detail = self.fetch_spotify_playlist_detail(pl_id, &col.title).await?;
            if let Ok(mut st) = self.ui_state.write() {
                st.active_yt_collection = Some(detail.clone());
            }
            return Ok(detail);
        }
        self.open_yt_collection(&col.browse_id).await
    }

    pub async fn sync_apple_music_library(&self) -> Result<usize, String> {
        let prefs = self.prefs_repo.load();
        let playlists = self
            .apple
            .sync_personal_playlists(&prefs.apple_music_token, Some(&prefs.apple_developer_token))
            .await?;
        let count = playlists.len();
        if let Ok(mut st) = self.ui_state.write() {
            st.synced_apple_playlists = playlists;
        }
        Ok(count)
    }

    async fn fetch_spotify_access_token(&self) -> Result<String, String> {
        let prefs = self.prefs_repo.load();
        let sp_dc = prefs.spotify_cookie.trim().to_string();
        if sp_dc.is_empty() {
            return Err("Paste your Spotify sp_dc cookie first".to_string());
        }
        let cookie_header = if sp_dc.contains("sp_dc=") {
            sp_dc
        } else {
            format!("sp_dc={sp_dc}")
        };
        let http = &self.http;
        let resp = http
            .get("https://open.spotify.com/get_access_token?reason=transport&productType=web_player")
            .header("Cookie", cookie_header)
            .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/126.0 Safari/537.36")
            .send()
            .await
            .map_err(|e| format!("Spotify token request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Spotify rejected sp_dc cookie (HTTP {})", resp.status()));
        }
        let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        val.get("accessToken")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| "Spotify accessToken missing in response".to_string())
    }

    pub async fn sync_spotify_library(&self) -> Result<usize, String> {
        let token = self.fetch_spotify_access_token().await?;
        let http = &self.http;
        let resp = http
            .get("https://api.spotify.com/v1/me/playlists?limit=50")
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .await
            .map_err(|e| format!("Spotify playlists request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Spotify API error (HTTP {})", resp.status()));
        }
        let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        let items = val.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let playlists: Vec<YtCollection> = items
            .iter()
            .filter_map(|item| {
                let id = item.get("id")?.as_str()?;
                let name = item.get("name")?.as_str()?.to_string();
                let count = item
                    .get("tracks")
                    .and_then(|t| t.get("total"))
                    .and_then(|n| n.as_u64())
                    .unwrap_or(0);
                let art = item
                    .get("images")
                    .and_then(|imgs| imgs.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|img| img.get("url"))
                    .and_then(|u| u.as_str())
                    .map(|s| s.to_string());
                Some(YtCollection {
                    browse_id: format!("spotify:playlist:{id}"),
                    title: name,
                    subtitle: format!("Spotify · {count} tracks"),
                    art_uri: art,
                    kind: "PLAYLIST".to_string(),
                })
            })
            .collect();
        let count = playlists.len();
        if let Ok(mut st) = self.ui_state.write() {
            st.synced_spotify_playlists = playlists;
        }
        Ok(count)
    }

    async fn fetch_spotify_playlist_detail(
        &self,
        playlist_id: &str,
        title: &str,
    ) -> Result<YtCollectionDetail, String> {
        let token = self.fetch_spotify_access_token().await?;
        let http = &self.http;
        let url = format!("https://api.spotify.com/v1/playlists/{playlist_id}/tracks?limit=100");
        let resp = http
            .get(&url)
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("Spotify playlist fetch failed (HTTP {})", resp.status()));
        }
        let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        let items = val.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let mut tracks = Vec::new();
        for entry in &items {
            let Some(t) = entry.get("track") else { continue };
            let Some(name) = t.get("name").and_then(|v| v.as_str()) else { continue };
            let id = t.get("id").and_then(|v| v.as_str()).unwrap_or(name);
            let artist = t
                .get("artists")
                .and_then(|a| a.as_array())
                .and_then(|arr| arr.first())
                .and_then(|a| a.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown");
            let album = t
                .get("album")
                .and_then(|a| a.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("Spotify");
            let dur = t.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(0);
            let art = t
                .get("album")
                .and_then(|a| a.get("images"))
                .and_then(|imgs| imgs.as_array())
                .and_then(|arr| arr.first())
                .and_then(|img| img.get("url"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            tracks.push(Track {
                id: cadence_core::stable_track_id(&format!("spotify:track:{id}")),
                title: name.to_string(),
                artist: artist.to_string(),
                album: album.to_string(),
                album_id: cadence_core::stable_track_id(&format!("spotify:playlist:{playlist_id}")),
                duration_ms: dur,
                content_uri: None,
                art_uri: art,
                palette_key: "emerald".to_string(),
                codec_label: "Spotify".to_string(),
                is_lossless: false,
                lyrics: Vec::new(),
                yt_video_id: None,
                synced_lyrics: Vec::new(),
                motion_poster_url: None,
            });
        }
        Ok(YtCollectionDetail {
            browse_id: format!("spotify:playlist:{playlist_id}"),
            title: title.to_string(),
            subtitle: format!("Spotify · {} tracks", tracks.len()),
            meta: None,
            art_uri: tracks.first().and_then(|t| t.art_uri.clone()),
            kind: "PLAYLIST".to_string(),
            tracks,
            albums: Vec::new(),
            motion_poster_url: None,
            upgraded_art_uri: None,
        })
    }

    pub async fn download_track(&self, track: &Track) -> Result<String, String> {
        let mut resolved = track.clone();
        if resolved.yt_video_id.is_none() {
            let q = format!("{} {}", resolved.title, resolved.artist);
            let matches = self.innertube.search_songs(&q).await.map_err(|e| e.to_string())?;
            if let Some(first) = matches.into_iter().next() {
                resolved.yt_video_id = first.yt_video_id;
            }
        }
        let vid = resolved
            .yt_video_id
            .clone()
            .ok_or_else(|| "Could not resolve stream for offline download".to_string())?;
        let stream = self.innertube.resolve_stream(&vid).await.map_err(|e| e.to_string())?;
        let ext = if stream.mime_type.contains("webm") || stream.mime_type.contains("opus") {
            "webm"
        } else {
            "m4a"
        };
        self.downloads
            .download_stream(&resolved, &stream.url, &stream.codec_label, ext)
            .await?;
        let updated = self.downloads.load_downloaded_tracks();
        if let Ok(mut st) = self.ui_state.write() {
            st.downloaded_tracks = updated;
        }
        Ok(format!("Downloaded \"{}\"", track.title))
    }

    pub fn delete_download(&self, video_id: &str) {
        self.downloads.delete_download(video_id);
        let updated = self.downloads.load_downloaded_tracks();
        if let Ok(mut st) = self.ui_state.write() {
            st.downloaded_tracks = updated;
        }
    }

    pub async fn import_playlist_url(&self, raw_url: &str) -> Result<String, String> {
        let parsed = PlaylistImporter::parse_url(raw_url)
            .await
            .ok_or_else(|| "Could not parse playlist URL".to_string())?;
        if let Some(bid) = parsed.yt_browse_id {
            let detail = self.open_yt_collection(&bid).await?;
            return Ok(format!("Loaded {} ({} tracks)", detail.title, detail.tracks.len()));
        }
        let mut tracks = Vec::new();
        for q in parsed.track_queries.iter().take(25) {
            if let Ok(mut found) = self.innertube.search_songs(q).await {
                if let Some(first) = found.drain(..).next() {
                    tracks.push(first);
                }
            }
        }
        let count = tracks.len();
        if let Ok(mut st) = self.ui_state.write() {
            st.active_yt_collection = Some(YtCollectionDetail {
                browse_id: format!("import:{}", parsed.playlist_name),
                title: parsed.playlist_name.clone(),
                subtitle: format!("Imported · {count} tracks"),
                meta: None,
                art_uri: parsed.art_uri,
                kind: "PLAYLIST".to_string(),
                tracks,
                albums: Vec::new(),
                motion_poster_url: None,
                upgraded_art_uri: None,
            });
        }
        Ok(format!("Imported {} ({count} tracks)", parsed.playlist_name))
    }

    pub async fn resolve_playback_uri(&self, track: &Track) -> Result<(String, String), String> {
        if let Some(vid) = &track.yt_video_id {
            if let Some(local) = self.downloads.local_file_for(vid) {
                return Ok((format!("file://{}", local.to_string_lossy()), "Offline".to_string()));
            }
            let stream = self
                .innertube
                .resolve_stream(vid)
                .await
                .map_err(|e| e.to_string())?;
            return Ok((stream.url, stream.codec_label));
        }
        if let Some(uri) = &track.content_uri {
            return Ok((uri.clone(), track.codec_label.clone()));
        }
        // Apple Music / Spotify catalog track without direct URI: resolve via YouTube Music stream
        let q = format!("{} {}", track.title, track.artist);
        let found = self
            .innertube
            .search_songs(&q)
            .await
            .map_err(|e| format!("Stream match failed: {e}"))?;
        let first = found
            .into_iter()
            .find(|t| t.yt_video_id.is_some())
            .ok_or_else(|| "No playable stream match found".to_string())?;
        let vid = first.yt_video_id.unwrap();
        if let Some(local) = self.downloads.local_file_for(&vid) {
            return Ok((format!("file://{}", local.to_string_lossy()), "Offline".to_string()));
        }
        let stream = self
            .innertube
            .resolve_stream(&vid)
            .await
            .map_err(|e| e.to_string())?;
        Ok((stream.url, stream.codec_label))
    }

    pub async fn resolve_and_store_lyrics(&self, track: &Track) -> Option<LyricsDocument> {
        let doc = self.lyrics_repo.resolve_lyrics(track, &self.innertube).await;
        if let Ok(mut guard) = self.lyrics_doc.write() {
            *guard = doc.clone();
        }
        doc
    }

    pub fn add_nectar_manual_peer(&self, host_port: &str) -> Result<NectarPeer, String> {
        let peer = self.nectar.add_manual_peer(host_port)?;
        if let Ok(mut st) = self.nectar_state.write() {
            st.peers = self.nectar.peers();
            st.last_error = None;
        }
        Ok(peer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_imports_autoeq_and_toggles_modes() {
        let ctrl = AppController::new();
        assert!(ctrl.toggle_shuffle());
        assert_eq!(ctrl.cycle_repeat(), RepeatMode::All);
        assert_eq!(ctrl.cycle_repeat(), RepeatMode::One);
        assert_eq!(ctrl.cycle_repeat(), RepeatMode::Off);

        let name = ctrl
            .import_autoeq_text(
                "# Test Target\nPreamp: -3.0 dB\nFilter 1: ON PK Fc 1000 Hz Gain 2.0 dB Q 1.4",
                "Fallback",
            )
            .unwrap();
        assert_eq!(name, "Test Target");
        let dsp = ctrl.dsp_config.read().unwrap();
        assert!(dsp.enabled);
        assert_eq!(dsp.active_peq_count(), 1);
    }
}
