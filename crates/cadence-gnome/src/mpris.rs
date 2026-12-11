use cadence_core::Track;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use tokio::sync::mpsc;
use zbus::zvariant::{Array, OwnedValue, Value};
use zbus::{Connection, interface};

#[derive(Debug, Clone)]
pub enum MprisCommand {
    Play,
    Pause,
    PlayPause,
    Next,
    Previous,
    Stop,
    SeekOffsetUs(i64),
}

#[derive(Debug, Clone, Default)]
pub struct MprisSnapshot {
    pub is_playing: bool,
    pub track: Option<Track>,
    pub position_us: i64,
}

struct MediaPlayer2Root;

#[interface(name = "org.mpris.MediaPlayer2")]
impl MediaPlayer2Root {
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> String {
        "Cadence Music".to_string()
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        "io.github.cadence_music.App".to_string()
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec!["file".into(), "https".into(), "yt".into()]
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        vec![
            "audio/flac".into(),
            "audio/mpeg".into(),
            "audio/ogg".into(),
            "audio/opus".into(),
            "audio/mp4".into(),
            "audio/wav".into(),
        ]
    }
}

struct MediaPlayer2Player {
    snapshot: Arc<RwLock<MprisSnapshot>>,
    tx: mpsc::UnboundedSender<MprisCommand>,
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl MediaPlayer2Player {
    fn next(&self) {
        let _ = self.tx.send(MprisCommand::Next);
    }
    fn previous(&self) {
        let _ = self.tx.send(MprisCommand::Previous);
    }
    fn pause(&self) {
        let _ = self.tx.send(MprisCommand::Pause);
    }
    fn play_pause(&self) {
        let _ = self.tx.send(MprisCommand::PlayPause);
    }
    fn stop(&self) {
        let _ = self.tx.send(MprisCommand::Stop);
    }
    fn play(&self) {
        let _ = self.tx.send(MprisCommand::Play);
    }
    fn seek(&self, offset: i64) {
        let _ = self.tx.send(MprisCommand::SeekOffsetUs(offset));
    }

    #[zbus(property)]
    fn playback_status(&self) -> String {
        let snap = self.snapshot.read().ok();
        match snap.as_ref() {
            Some(s) if s.track.is_none() => "Stopped".into(),
            Some(s) if s.is_playing => "Playing".into(),
            _ => "Paused".into(),
        }
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let mut map: HashMap<String, OwnedValue> = HashMap::new();
        if let Ok(snap) = self.snapshot.read() {
            if let Some(t) = &snap.track {
                if let Ok(v) = OwnedValue::try_from(Value::from(t.title.clone())) {
                    map.insert("xesam:title".into(), v);
                }
                if let Ok(v) = OwnedValue::try_from(Value::from(Array::from(vec![t.artist.clone()]))) {
                    map.insert("xesam:artist".into(), v);
                }
                if let Ok(v) = OwnedValue::try_from(Value::from(t.album.clone())) {
                    map.insert("xesam:album".into(), v);
                }
                if let Ok(v) = OwnedValue::try_from(Value::from((t.duration_ms * 1000) as i64)) {
                    map.insert("mpris:length".into(), v);
                }
                if let Some(art) = &t.art_uri {
                    if let Ok(v) = OwnedValue::try_from(Value::from(art.clone())) {
                        map.insert("mpris:artUrl".into(), v);
                    }
                }
            }
        }
        map
    }

    #[zbus(property)]
    fn position(&self) -> i64 {
        self.snapshot.read().map(|s| s.position_us).unwrap_or(0)
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

pub async fn start_mpris_service(
    snapshot: Arc<RwLock<MprisSnapshot>>,
    tx: mpsc::UnboundedSender<MprisCommand>,
) -> zbus::Result<Connection> {
    let conn = Connection::session().await?;
    conn.object_server()
        .at("/org/mpris/MediaPlayer2", MediaPlayer2Root)
        .await?;
    conn.object_server()
        .at("/org/mpris/MediaPlayer2", MediaPlayer2Player { snapshot, tx })
        .await?;
    conn.request_name("org.mpris.MediaPlayer2.cadence").await?;
    Ok(conn)
}
