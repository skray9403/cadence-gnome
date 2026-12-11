use crate::models::{Track, stable_track_id};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadedTrackEntry {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub art_uri: Option<String>,
    pub file_path: String,
    pub codec_label: String,
}

impl DownloadedTrackEntry {
    pub fn to_track(&self) -> Track {
        Track {
            id: stable_track_id(&format!("dl::{}", self.video_id)),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            album_id: stable_track_id(&format!("album::{}::{}", self.album, self.artist)),
            duration_ms: self.duration_ms,
            content_uri: Some(format!("file://{}", self.file_path)),
            art_uri: self.art_uri.clone(),
            palette_key: "emerald".to_string(),
            codec_label: format!("Offline · {}", self.codec_label),
            is_lossless: false,
            lyrics: Vec::new(),
            yt_video_id: Some(self.video_id.clone()),
            synced_lyrics: Vec::new(),
            motion_poster_url: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DownloadManager {
    base_dir: PathBuf,
}

impl DownloadManager {
    pub fn xdg_default() -> Self {
        let base_dir = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cadence-music")
            .join("downloads");
        Self { base_dir }
    }

    pub fn at_dir(dir: impl AsRef<Path>) -> Self {
        Self {
            base_dir: dir.as_ref().to_path_buf(),
        }
    }

    fn index_file(&self) -> PathBuf {
        self.base_dir.join("index.json")
    }

    pub fn local_file_for(&self, video_id: &str) -> Option<PathBuf> {
        let entries = self.load_entries();
        entries
            .into_iter()
            .find(|e| e.video_id == video_id)
            .map(|e| PathBuf::from(e.file_path))
            .filter(|p| p.exists())
    }

    pub fn load_entries(&self) -> Vec<DownloadedTrackEntry> {
        fs::read_to_string(self.index_file())
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<DownloadedTrackEntry>>(&raw).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|e| Path::new(&e.file_path).exists())
            .collect()
    }

    pub fn load_downloaded_tracks(&self) -> Vec<Track> {
        self.load_entries().into_iter().map(|e| e.to_track()).collect()
    }

    pub async fn download_stream(
        &self,
        track: &Track,
        stream_url: &str,
        codec_label: &str,
        ext: &str,
    ) -> Result<DownloadedTrackEntry, String> {
        let video_id = track
            .yt_video_id
            .clone()
            .ok_or_else(|| "Track has no YouTube video ID".to_string())?;
        fs::create_dir_all(&self.base_dir).map_err(|e| e.to_string())?;
        let dest = self.base_dir.join(format!("{video_id}.{ext}"));

        let client = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (X11; Linux x86_64) CadenceMusic/1.0")
            .build()
            .map_err(|e| e.to_string())?;
        let bytes = client
            .get(stream_url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?
            .bytes()
            .await
            .map_err(|e| e.to_string())?;

        let tmp = dest.with_extension("part");
        tokio::fs::write(&tmp, &bytes).await.map_err(|e| e.to_string())?;
        tokio::fs::rename(&tmp, &dest).await.map_err(|e| e.to_string())?;

        let entry = DownloadedTrackEntry {
            video_id: video_id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration_ms: track.duration_ms,
            art_uri: track.art_uri.clone(),
            file_path: dest.to_string_lossy().into_owned(),
            codec_label: codec_label.to_string(),
        };

        let mut entries = self.load_entries();
        entries.retain(|e| e.video_id != video_id);
        entries.insert(0, entry.clone());
        self.save_entries(&entries).map_err(|e| e.to_string())?;
        Ok(entry)
    }

    pub fn delete_download(&self, video_id: &str) {
        let mut entries = self.load_entries();
        if let Some(pos) = entries.iter().position(|e| e.video_id == video_id) {
            let removed = entries.remove(pos);
            let _ = fs::remove_file(removed.file_path);
            let _ = self.save_entries(&entries);
        }
    }

    fn save_entries(&self, entries: &[DownloadedTrackEntry]) -> std::io::Result<()> {
        fs::create_dir_all(&self.base_dir)?;
        let tmp = self.index_file().with_extension("json.tmp");
        let body = serde_json::to_string_pretty(entries)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(&tmp, body)?;
        fs::rename(tmp, self.index_file())?;
        Ok(())
    }
}
