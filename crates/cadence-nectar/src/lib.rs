use cadence_core::{Track, stable_track_id};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

pub const MDNS_SERVICE_TYPE: &str = "_nectarcast._udp";
const MAX_FRAME_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NectarPlatform {
    Android = 0,
    Windows = 1,
    Linux = 2,
    Tizen = 3,
    Unknown = 4,
}

impl NectarPlatform {
    pub fn from_ordinal(ord: u64) -> Self {
        match ord {
            0 => Self::Android,
            1 => Self::Windows,
            2 => Self::Linux,
            3 => Self::Tizen,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Android => "Android",
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::Tizen => "TV",
            Self::Unknown => "Device",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NectarPeer {
    pub device_id: String,
    pub display_name: String,
    pub platform: NectarPlatform,
    pub host: String,
    pub port: u16,
    pub transport_label: String,
    pub is_manual: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NectarLinkUiState {
    pub device_name: String,
    pub local_endpoint: String,
    pub is_scanning: bool,
    pub peers: Vec<NectarPeer>,
    pub active_peer: Option<NectarPeer>,
    pub remote_controlling_us: Option<String>,
    pub transferring_device_id: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct IncomingHandoff {
    pub controller_name: String,
    pub active_video_id: String,
    pub position_ms: u64,
    pub is_playing: bool,
    pub queue: Vec<Track>,
}

#[derive(Debug, Clone)]
pub enum NectarEvent {
    Handoff(IncomingHandoff),
    Command { action: String, position_ms: Option<u64> },
    Released,
}

/// Wire-compatible NectarLink LAN transport (4-byte big-endian length-prefixed JSON over TCP).
/// Interoperates 1:1 with Android Cadence's `NectarLinkManager.kt`.
#[derive(Clone)]
pub struct NectarLinkService {
    pub device_id: String,
    pub device_name: String,
    listen_port: Arc<AtomicU64>,
    transfer_seq: Arc<AtomicU64>,
    state_version: Arc<AtomicU64>,
    peers: Arc<RwLock<HashMap<String, NectarPeer>>>,
}

impl NectarLinkService {
    pub fn new(device_name: impl Into<String>) -> Self {
        let mut bytes = [0u8; 16];
        rand::rng().fill_bytes(&mut bytes);
        let device_id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            device_id,
            device_name: device_name.into(),
            listen_port: Arc::new(AtomicU64::new(0)),
            transfer_seq: Arc::new(AtomicU64::new(now_ms)),
            state_version: Arc::new(AtomicU64::new(1)),
            peers: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn start_server(&self, tx: mpsc::UnboundedSender<NectarEvent>) -> std::io::Result<SocketAddr> {
        let listener = TcpListener::bind("0.0.0.0:0").await?;
        let addr = listener.local_addr()?;
        self.listen_port.store(addr.port() as u64, Ordering::Relaxed);

        tokio::spawn(async move {
            while let Ok((stream, _peer)) = listener.accept().await {
                let tx_c = tx.clone();
                tokio::spawn(async move {
                    let _ = handle_client(stream, tx_c).await;
                });
            }
        });
        Ok(addr)
    }

    pub fn add_manual_peer(&self, host_port: &str) -> Result<NectarPeer, String> {
        let (host, port_s) = host_port
            .trim()
            .split_once(':')
            .ok_or_else(|| "Enter host:port (e.g. 192.168.1.42:41234)".to_string())?;
        let port: u16 = port_s
            .trim()
            .parse()
            .map_err(|_| "Invalid port number".to_string())?;
        if host.trim().is_empty() || port == 0 {
            return Err("Enter host:port (e.g. 192.168.1.42:41234)".to_string());
        }
        let peer = NectarPeer {
            device_id: format!("manual-{}-{port}", host.trim()),
            display_name: format!("NectarLink ({})", host.trim()),
            platform: NectarPlatform::Unknown,
            host: host.trim().to_string(),
            port,
            transport_label: "Direct · TCP".to_string(),
            is_manual: true,
        };
        if let Ok(mut map) = self.peers.write() {
            map.insert(peer.device_id.clone(), peer.clone());
        }
        Ok(peer)
    }

    pub fn peers(&self) -> Vec<NectarPeer> {
        let mut list: Vec<NectarPeer> = self
            .peers
            .read()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        list.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()));
        list
    }

    pub async fn handoff_to_peer(
        &self,
        peer: &NectarPeer,
        current_track: &Track,
        position_ms: u64,
        is_playing: bool,
        queue: &[Track],
    ) -> Result<(), String> {
        let video_id = current_track
            .yt_video_id
            .as_ref()
            .ok_or_else(|| "Play a YouTube Music track to cast via NectarLink".to_string())?;

        let mut items = vec![current_track.clone()];
        for t in queue {
            if t.yt_video_id.as_deref() != Some(video_id.as_str()) && t.yt_video_id.is_some() {
                items.push(t.clone());
            }
            if items.len() >= 30 {
                break;
            }
        }

        let queue_json: Vec<Value> = items
            .iter()
            .map(|t| {
                json!({
                    "videoId": t.yt_video_id.as_deref().unwrap_or(""),
                    "title": t.title,
                    "artists": [t.artist],
                    "durationSec": (t.duration_ms / 1000) as u32,
                    "thumbnailUrl": t.art_uri,
                })
            })
            .collect();

        let sent_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        let frame = json!({
            "type": "handoff",
            "transferId": self.transfer_seq.fetch_add(1, Ordering::Relaxed) + 1,
            "stateVersion": self.state_version.fetch_add(1, Ordering::Relaxed) + 1,
            "sentAtUnixMs": sent_at,
            "controllerDeviceId": self.device_id,
            "controllerName": self.device_name,
            "controllerPort": self.listen_port.load(Ordering::Relaxed),
            "activeVideoId": video_id,
            "positionMs": position_ms,
            "isPlaying": is_playing,
            "volume": 1.0,
            "repeatMode": 0,
            "queueTitle": "Cadence",
            "queue": queue_json,
            "queueIndex": 0,
        });

        send_frame(&peer.host, peer.port, &frame).await?;
        Ok(())
    }

    pub async fn send_remote_command(
        &self,
        peer: &NectarPeer,
        action: &str,
        position_ms: Option<u64>,
    ) -> Result<(), String> {
        let mut frame = json!({
            "type": "command",
            "senderDeviceId": self.device_id,
            "stateVersion": self.state_version.fetch_add(1, Ordering::Relaxed) + 1,
            "action": action,
        });
        if let Some(pos) = position_ms {
            frame["positionMs"] = json!(pos);
        }
        send_frame(&peer.host, peer.port, &frame).await?;
        Ok(())
    }

    pub async fn release_peer(&self, peer: &NectarPeer) -> Result<(), String> {
        let frame = json!({
            "type": "release",
            "senderDeviceId": self.device_id,
        });
        send_frame(&peer.host, peer.port, &frame).await?;
        Ok(())
    }
}

async fn send_frame(host: &str, port: u16, payload: &Value) -> Result<Value, String> {
    let mut stream = TcpStream::connect((host, port))
        .await
        .map_err(|e| format!("Could not reach {host}:{port}: {e}"))?;
    let body = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    let len = (body.len() as u32).to_be_bytes();
    stream.write_all(&len).await.map_err(|e| e.to_string())?;
    stream.write_all(&body).await.map_err(|e| e.to_string())?;
    stream.flush().await.map_err(|e| e.to_string())?;

    let mut ack_len_buf = [0u8; 4];
    stream.read_exact(&mut ack_len_buf).await.map_err(|e| e.to_string())?;
    let ack_len = u32::from_be_bytes(ack_len_buf) as usize;
    if ack_len == 0 || ack_len > MAX_FRAME_BYTES {
        return Err("Invalid response from peer".to_string());
    }
    let mut ack_bytes = vec![0u8; ack_len];
    stream.read_exact(&mut ack_bytes).await.map_err(|e| e.to_string())?;
    let ack: Value = serde_json::from_slice(&ack_bytes).map_err(|e| e.to_string())?;
    if !ack.get("accepted").and_then(Value::as_bool).unwrap_or(false) {
        let msg = ack
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("Peer declined request");
        return Err(msg.to_string());
    }
    Ok(ack)
}

async fn handle_client(mut stream: TcpStream, tx: mpsc::UnboundedSender<NectarEvent>) -> std::io::Result<()> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Ok(());
    }
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body).await?;
    let Ok(val) = serde_json::from_slice::<Value>(&body) else {
        return Ok(());
    };

    let accepted = match val.get("type").and_then(Value::as_str) {
        Some("handoff") => {
            let active_video_id = val
                .get("activeVideoId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let controller_name = val
                .get("controllerName")
                .and_then(Value::as_str)
                .unwrap_or("NectarLink Device")
                .to_string();
            let position_ms = val.get("positionMs").and_then(Value::as_u64).unwrap_or(0);
            let is_playing = val.get("isPlaying").and_then(Value::as_bool).unwrap_or(true);
            let queue: Vec<Track> = val
                .get("queue")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|o| {
                            let vid = o.get("videoId")?.as_str()?.to_string();
                            if vid.is_empty() {
                                return None;
                            }
                            let artist = o
                                .get("artists")
                                .and_then(Value::as_array)
                                .map(|a| {
                                    a.iter()
                                        .filter_map(Value::as_str)
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                })
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| "YouTube Music".to_string());
                            Some(Track {
                                id: stable_track_id(&vid),
                                title: o
                                    .get("title")
                                    .and_then(Value::as_str)
                                    .unwrap_or("YouTube Track")
                                    .to_string(),
                                artist,
                                album: "NectarLink".to_string(),
                                album_id: 0,
                                duration_ms: o.get("durationSec").and_then(Value::as_u64).unwrap_or(0) * 1000,
                                content_uri: Some(format!("yt://{vid}")),
                                art_uri: o.get("thumbnailUrl").and_then(Value::as_str).map(str::to_string),
                                palette_key: "midnight".to_string(),
                                codec_label: "NectarLink".to_string(),
                                is_lossless: false,
                                lyrics: Vec::new(),
                                yt_video_id: Some(vid),
                                synced_lyrics: Vec::new(),
                                motion_poster_url: None,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();

            let _ = tx.send(NectarEvent::Handoff(IncomingHandoff {
                controller_name,
                active_video_id,
                position_ms,
                is_playing,
                queue,
            }));
            true
        }
        Some("command") => {
            let action = val
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let position_ms = val.get("positionMs").and_then(Value::as_u64);
            let _ = tx.send(NectarEvent::Command { action, position_ms });
            true
        }
        Some("release") => {
            let _ = tx.send(NectarEvent::Released);
            true
        }
        _ => false,
    };

    let ack = serde_json::to_vec(&json!({ "accepted": accepted })).unwrap_or_default();
    stream.write_all(&(ack.len() as u32).to_be_bytes()).await?;
    stream.write_all(&ack).await?;
    stream.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn handoff_roundtrip_over_loopback_tcp() {
        let receiver = NectarLinkService::new("Fedora GNOME");
        let sender = NectarLinkService::new("Android Phone");
        let (tx, mut rx) = mpsc::unbounded_channel();
        let addr = receiver.start_server(tx).await.unwrap();

        let peer = sender
            .add_manual_peer(&format!("127.0.0.1:{}", addr.port()))
            .unwrap();
        let track = Track {
            id: 42,
            title: "Instant Crush".into(),
            artist: "Daft Punk".into(),
            album: "RAM".into(),
            album_id: 1,
            duration_ms: 337_000,
            content_uri: Some("yt://a5uQMwRMHcs".into()),
            art_uri: None,
            palette_key: "terracotta".into(),
            codec_label: "YT Music".into(),
            is_lossless: false,
            lyrics: vec![],
            yt_video_id: Some("a5uQMwRMHcs".into()),
            synced_lyrics: vec![],
            motion_poster_url: None,
        };
        sender.handoff_to_peer(&peer, &track, 45_000, true, &[]).await.unwrap();
        match rx.recv().await.unwrap() {
            NectarEvent::Handoff(h) => {
                assert_eq!(h.active_video_id, "a5uQMwRMHcs");
                assert_eq!(h.position_ms, 45_000);
                assert!(h.is_playing);
                assert_eq!(h.queue.len(), 1);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
}
