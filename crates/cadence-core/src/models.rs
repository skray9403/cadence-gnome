use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AppThemeMode {
    #[default]
    System,
    Light,
    Dark,
    Amoled,
}

impl AppThemeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::Amoled => "AMOLED",
        }
    }

    pub const ALL: [Self; 4] = [Self::System, Self::Light, Self::Dark, Self::Amoled];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LibraryFilter {
    #[default]
    All,
    Lossless,
    Favorites,
    Offline,
}

impl LibraryFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Lossless => "Lossless",
            Self::Favorites => "Favorites",
            Self::Offline => "Offline",
        }
    }

    pub const ALL: [Self; 4] = [Self::All, Self::Lossless, Self::Favorites, Self::Offline];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::All => "Repeat all",
            Self::One => "Repeat one",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CadencePreferences {
    pub now_playing_blur_strength: f32,
    pub apple_music_cross_match: bool,
    pub usb_direct_audio: bool,
    pub yt_cookie: String,
    pub apple_music_token: String,
    pub apple_developer_token: String,
    pub spotify_cookie: String,
    pub dsp_config_json: String,
    pub theme_mode: AppThemeMode,
    pub breathing_backdrop_enabled: bool,
    pub crossfade_seconds: u32,
    pub gapless_playback: bool,
    pub autoplay_infinity: bool,
    pub clean_studio_guard: bool,
    pub smart_cache_cap_gb: u32,
    pub local_music_dirs: Vec<String>,
}

impl Default for CadencePreferences {
    fn default() -> Self {
        Self {
            now_playing_blur_strength: 0.085,
            apple_music_cross_match: true,
            usb_direct_audio: true,
            yt_cookie: String::new(),
            apple_music_token: String::new(),
            apple_developer_token: String::new(),
            spotify_cookie: String::new(),
            dsp_config_json: String::new(),
            theme_mode: AppThemeMode::System,
            breathing_backdrop_enabled: true,
            crossfade_seconds: 0,
            gapless_playback: true,
            autoplay_infinity: true,
            clean_studio_guard: true,
            smart_cache_cap_gb: 2,
            local_music_dirs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StatRankItem {
    pub name: String,
    pub subtitle: String,
    pub art_uri: Option<String>,
    pub play_count: usize,
    pub total_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ListeningStatsSnapshot {
    pub total_plays: usize,
    pub total_minutes: u64,
    pub streak_days: usize,
    pub top_artists: Vec<StatRankItem>,
    pub top_albums: Vec<StatRankItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_id: i64,
    pub duration_ms: u64,
    pub content_uri: Option<String>,
    pub art_uri: Option<String>,
    pub palette_key: String,
    pub codec_label: String,
    pub is_lossless: bool,
    pub lyrics: Vec<String>,
    pub yt_video_id: Option<String>,
    pub synced_lyrics: Vec<(u64, String)>,
    pub motion_poster_url: Option<String>,
}

impl Track {
    pub fn formatted_duration(&self) -> String {
        if self.duration_ms == 0 {
            return String::new();
        }
        let total_seconds = self.duration_ms / 1000;
        let minutes = total_seconds / 60;
        let seconds = total_seconds % 60;
        format!("{minutes}:{seconds:02}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Album {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub art_uri: Option<String>,
    pub palette_key: String,
    pub track_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YtCollection {
    pub browse_id: String,
    pub title: String,
    pub subtitle: String,
    pub art_uri: Option<String>,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YtCollectionDetail {
    pub browse_id: String,
    pub title: String,
    pub subtitle: String,
    pub meta: Option<String>,
    pub art_uri: Option<String>,
    pub kind: String,
    pub tracks: Vec<Track>,
    pub albums: Vec<YtCollection>,
    pub motion_poster_url: Option<String>,
    pub upgraded_art_uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct YtShelf {
    pub title: String,
    pub tracks: Vec<Track>,
    pub collections: Vec<YtCollection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct UsbAudioState {
    pub connected: bool,
    pub device_name: Option<String>,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u32>,
    pub bit_perfect_active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PlayerUiState {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub favorite_ids: HashSet<i64>,
    pub active_filter: LibraryFilter,
    pub search_query: String,
    pub current_track: Option<Track>,
    pub is_playing: bool,
    pub is_shuffle_enabled: bool,
    pub repeat_mode: RepeatMode,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub is_scanning: bool,
    pub yt_home_tracks: Vec<Track>,
    pub yt_search_results: Vec<Track>,
    pub yt_search_artists: Vec<YtCollection>,
    pub yt_search_albums: Vec<YtCollection>,
    pub apple_search_playlists: Vec<YtCollection>,
    pub synced_apple_playlists: Vec<YtCollection>,
    pub synced_spotify_playlists: Vec<YtCollection>,
    pub yt_queue: Vec<Track>,
    pub is_searching_yt: bool,
    pub is_loading_yt_home: bool,
    pub yt_home_shelves: Vec<YtShelf>,
    pub yt_recommended_tracks: Vec<Track>,
    pub yt_albums: Vec<YtCollection>,
    pub is_loading_yt_browse: bool,
    pub active_yt_collection: Option<YtCollectionDetail>,
    pub yt_account_name: Option<String>,
    pub yt_account_handle: Option<String>,
    pub yt_account_avatar: Option<String>,
    pub usb_audio: UsbAudioState,
    pub show_pronunciation: bool,
    pub downloaded_tracks: Vec<Track>,
    pub download_progress: HashMap<String, f32>,
    pub preferences: CadencePreferences,
    pub sleep_timer_remaining_ms: u64,
    pub sleep_timer_mode: String,
    pub playback_speed: f32,
    pub playback_pitch: f32,
    pub pinned_collections: Vec<YtCollection>,
    pub listening_stats: ListeningStatsSnapshot,
    pub is_auto_mixing: bool,
    pub toast_message: Option<String>,
    pub import_status_message: Option<String>,
}

impl PlayerUiState {
    pub fn is_yt_logged_in(&self) -> bool {
        !self.preferences.yt_cookie.trim().is_empty()
    }

    pub fn downloaded_video_ids(&self) -> HashSet<String> {
        self.downloaded_tracks
            .iter()
            .filter_map(|t| t.yt_video_id.clone())
            .collect()
    }

    pub fn progress(&self) -> f32 {
        if self.duration_ms > 0 {
            (self.position_ms as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn filtered_tracks(&self) -> Vec<Track> {
        match self.active_filter {
            LibraryFilter::All => self.tracks.clone(),
            LibraryFilter::Lossless => self.tracks.iter().filter(|t| t.is_lossless).cloned().collect(),
            LibraryFilter::Favorites => self
                .tracks
                .iter()
                .filter(|t| self.favorite_ids.contains(&t.id))
                .cloned()
                .collect(),
            LibraryFilter::Offline => {
                if !self.downloaded_tracks.is_empty() {
                    self.downloaded_tracks.clone()
                } else {
                    self.tracks.iter().filter(|t| t.yt_video_id.is_none()).cloned().collect()
                }
            }
        }
    }

    pub fn local_search_results(&self) -> Vec<Track> {
        let q = self.search_query.trim().to_lowercase();
        if q.is_empty() {
            return self.tracks.clone();
        }
        self.tracks
            .iter()
            .filter(|t| {
                t.title.to_lowercase().contains(&q)
                    || t.artist.to_lowercase().contains(&q)
                    || t.album.to_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }

    pub fn up_next_tracks(&self) -> Vec<Track> {
        if let Some(cur) = &self.current_track {
            if cur.yt_video_id.is_some() && !self.yt_queue.is_empty() {
                if let Some(idx) = self.yt_queue.iter().position(|t| t.yt_video_id == cur.yt_video_id) {
                    return self.yt_queue[idx + 1..].to_vec();
                }
                return self.yt_queue.clone();
            }
            if !self.tracks.is_empty() {
                if let Some(idx) = self.tracks.iter().position(|t| t.id == cur.id) {
                    let mut out = self.tracks[idx + 1..].to_vec();
                    out.extend_from_slice(&self.tracks[..idx]);
                    return out;
                }
                return self.tracks.clone();
            }
        }
        Vec::new()
    }
}

pub fn stable_track_id(seed: &str) -> i64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in seed.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    (hash & 0x7fff_ffff) as i64
}
