use crate::models::{Album, Track, stable_track_id};
use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub struct LocalLibraryScanner;

impl LocalLibraryScanner {
    const AUDIO_EXTENSIONS: &'static [&'static str] = &[
        "flac", "wav", "alac", "aiff", "aif", "mp3", "m4a", "aac", "ogg", "opus", "wv",
    ];

    pub fn default_music_dirs() -> Vec<PathBuf> {
        let mut dirs_out = Vec::new();
        if let Some(audio) = dirs::audio_dir() {
            if audio.exists() {
                dirs_out.push(audio);
            }
        }
        dirs_out
    }

    pub fn scan_dirs(roots: &[PathBuf]) -> (Vec<Track>, Vec<Album>) {
        let mut tracks = Vec::new();
        for root in roots {
            if !root.exists() {
                continue;
            }
            for entry in WalkDir::new(root).follow_links(true).into_iter().filter_map(Result::ok) {
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                if !Self::is_supported_audio(path) {
                    continue;
                }
                if let Some(track) = Self::inspect_file(path) {
                    tracks.push(track);
                }
            }
        }
        tracks.sort_by(|a, b| {
            a.album
                .to_lowercase()
                .cmp(&b.album.to_lowercase())
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        let albums = Self::group_albums(&tracks);
        (tracks, albums)
    }

    fn is_supported_audio(path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .map(|ext| Self::AUDIO_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
            .unwrap_or(false)
    }

    fn inspect_file(path: &Path) -> Option<Track> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("audio")
            .to_uppercase();
        let is_lossless = matches!(ext.as_str(), "FLAC" | "WAV" | "ALAC" | "AIFF" | "AIF" | "WV");
        let fallback_title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Unknown Track")
            .to_string();

        let (title, artist, album, duration_ms, codec_label) = match lofty::read_from_path(path) {
            Ok(tagged) => {
                let props = tagged.properties();
                let dur = props.duration().as_millis() as u64;
                let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
                let title = tag
                    .and_then(|t| t.title().map(|s| s.into_owned()))
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(fallback_title);
                let artist = tag
                    .and_then(|t| t.artist().map(|s| s.into_owned()))
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Unknown Artist".to_string());
                let album = tag
                    .and_then(|t| t.album().map(|s| s.into_owned()))
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Unknown Album".to_string());
                let label = match (props.sample_rate(), props.bit_depth()) {
                    (Some(sr), Some(bd)) if is_lossless => format!("{ext} · {bd}-bit / {} kHz", sr / 1000),
                    (Some(sr), None) => format!("{ext} · {} kHz", sr / 1000),
                    _ => ext.clone(),
                };
                (title, artist, album, dur, label)
            }
            Err(_) => (
                fallback_title,
                "Unknown Artist".to_string(),
                "Unknown Album".to_string(),
                0,
                ext,
            ),
        };

        let uri = format!("file://{}", path.to_string_lossy());
        let id = stable_track_id(&uri);
        let album_id = stable_track_id(&format!("album::{album}::{artist}"));
        Some(Track {
            id,
            title,
            artist,
            album,
            album_id,
            duration_ms,
            content_uri: Some(uri),
            art_uri: None,
            palette_key: "terracotta".to_string(),
            codec_label,
            is_lossless,
            lyrics: Vec::new(),
            yt_video_id: None,
            synced_lyrics: Vec::new(),
            motion_poster_url: None,
        })
    }

    pub fn group_albums(tracks: &[Track]) -> Vec<Album> {
        let mut by_id: HashMap<i64, Album> = HashMap::new();
        for t in tracks {
            by_id
                .entry(t.album_id)
                .and_modify(|a| a.track_count += 1)
                .or_insert_with(|| Album {
                    id: t.album_id,
                    title: t.album.clone(),
                    artist: t.artist.clone(),
                    art_uri: t.art_uri.clone(),
                    palette_key: t.palette_key.clone(),
                    track_count: 1,
                });
        }
        let mut albums: Vec<Album> = by_id.into_values().collect();
        albums.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        albums
    }
}
