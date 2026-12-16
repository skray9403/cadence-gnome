use cadence_core::{Track, stable_track_id};
use nectarcast::discovery::MdnsDiscovery;
use nectarcast::wire::{
    FramePayload, NectarFrame, PlaybackCommand, QueueTrack,
};
use nectarcast::{
    now_monotonic_us, race_quic_paths, CandidatePath, DeviceIdentity, QuicNode, QuicSession,
    TrustStore, TrustedPeer,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

pub const MDNS_SERVICE_TYPE: &str = "_nectarcast._udp.local.";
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
    #[serde(default = "default_proto_v1")]
    pub protocol_version: u8,
    #[serde(default)]
    pub trusted: bool,
    #[serde(default)]
    pub addresses: Vec<IpAddr>,
}

fn default_proto_v1() -> u8 {
    1
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NectarLinkUiState {
    pub device_name: String,
    pub local_endpoint: String,
    pub v2_quic_endpoint: String,
    pub v2_device_id: String,
    pub mdns_active: bool,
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
    PeersUpdated,
}

/// Dual-stack NectarCast v2 (QUIC + mutual Ed25519 TLS 1.3 + pure-Rust mDNS)
/// with backward-compatible NectarLink v1 TCP JSON fallback.
#[derive(Clone)]
pub struct NectarLinkService {
    pub device_id: String,
    pub device_name: String,
    listen_port: Arc<AtomicU64>,
    quic_port: Arc<AtomicU64>,
    transfer_seq: Arc<AtomicU64>,
    state_version: Arc<AtomicU64>,
    peers: Arc<RwLock<HashMap<String, NectarPeer>>>,
    identity: Arc<DeviceIdentity>,
    trust_store: TrustStore,
    quic_node: Arc<RwLock<Option<QuicNode>>>,
}

fn nectar_config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("cadence-music")
        .join("nectarcast")
}

impl NectarLinkService {
    pub fn new(device_name: impl Into<String>) -> Self {
        let name: String = device_name.into();
        let cfg_dir = nectar_config_dir();
        let _ = std::fs::create_dir_all(&cfg_dir);

        let identity = DeviceIdentity::load_or_create(&cfg_dir.join("identity.json"), &name)
            .unwrap_or_else(|_| DeviceIdentity::generate(&name));
        let trust_store = TrustStore::load_or_create(cfg_dir.join("trust_store.json"))
            .unwrap_or_else(|_| TrustStore::in_memory());

        let device_id = identity.device_id();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        Self {
            device_id,
            device_name: name,
            listen_port: Arc::new(AtomicU64::new(0)),
            quic_port: Arc::new(AtomicU64::new(0)),
            transfer_seq: Arc::new(AtomicU64::new(now_ms)),
            state_version: Arc::new(AtomicU64::new(1)),
            peers: Arc::new(RwLock::new(HashMap::new())),
            identity: Arc::new(identity),
            trust_store,
            quic_node: Arc::new(RwLock::new(None)),
        }
    }

    pub fn quic_port(&self) -> u16 {
        self.quic_port.load(Ordering::Relaxed) as u16
    }

    pub fn trust_store(&self) -> &TrustStore {
        &self.trust_store
    }

    pub fn trusted_peers(&self) -> Vec<TrustedPeer> {
        self.trust_store.list()
    }

    /// Starts both the legacy v1 TCP listener and the NectarCast v2 QUIC mTLS + mDNS stack.
    /// Binds QUIC (UDP) first and reuses the exact same port number for TCP so mDNS-discovered
    /// peers falling back to TCP connect without ECONNREFUSED.
    pub async fn start_server(&self, tx: mpsc::UnboundedSender<NectarEvent>) -> std::io::Result<SocketAddr> {
        let bind_quic: SocketAddr = "0.0.0.0:0".parse().expect("valid quic bind addr");
        let quic_node_res = QuicNode::bind(bind_quic, (*self.identity).clone(), self.trust_store.clone());
        let preferred_port = quic_node_res
            .as_ref()
            .ok()
            .and_then(|n| n.local_addr().ok())
            .map(|a| a.port())
            .unwrap_or(0);

        let listener = match TcpListener::bind(("0.0.0.0", preferred_port)).await {
            Ok(l) => l,
            Err(_) => TcpListener::bind("0.0.0.0:0").await?,
        };
        let tcp_addr = listener.local_addr()?;
        self.listen_port.store(tcp_addr.port() as u64, Ordering::Relaxed);

        let tx_tcp = tx.clone();
        tokio::spawn(async move {
            while let Ok((stream, _peer)) = listener.accept().await {
                let tx_c = tx_tcp.clone();
                tokio::spawn(async move {
                    let _ = handle_client(stream, tx_c).await;
                });
            }
        });

        // Start NectarCast v2 QUIC mTLS + mDNS discovery
        if let Ok(node) = quic_node_res {
            if let Ok(q_addr) = node.local_addr() {
                self.quic_port.store(q_addr.port() as u64, Ordering::Relaxed);
            }
            if let Ok(mut guard) = self.quic_node.write() {
                *guard = Some(node.clone());
            }

            let tx_quic = tx.clone();
            let node_accept = node.clone();
            tokio::spawn(async move {
                while let Ok(session) = node_accept.accept().await {
                    let tx_s = tx_quic.clone();
                    tokio::spawn(async move {
                        handle_quic_session(session, tx_s).await;
                    });
                }
            });

            // Pure-Rust mDNS advertise + browse for `_nectarcast._udp.local.`
            let dev_id = self.device_id.clone();
            let dev_name = self.device_name.clone();
            let q_port = self.quic_port();
            let peers_map = self.peers.clone();
            let trust = self.trust_store.clone();
            let tx_mdns = tx.clone();

            tokio::spawn(async move {
                if let Ok(mut mdns) = MdnsDiscovery::new() {
                    let _ = mdns.advertise(
                        &dev_id,
                        &dev_name,
                        q_port,
                        &["quic", "push", "clock", "ytmusic"],
                    );
                    if let Ok(receiver) = mdns.browse() {
                        // Move blocking mdns-sd Receiver polling onto a dedicated thread
                        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
                        std::thread::spawn(move || {
                            while let Ok(ev) = receiver.recv() {
                                if ev_tx.send(ev).is_err() {
                                    break;
                                }
                            }
                        });
                        while let Some(ev) = ev_rx.recv().await {
                            if let mdns_sd::ServiceEvent::ServiceResolved(info) = ev {
                                if let Some(dp) = MdnsDiscovery::parse_resolved(&info) {
                                    if dp.device_id == dev_id {
                                        continue;
                                    }
                                    let host = dp
                                        .addresses
                                        .iter()
                                        .find(|ip| ip.is_ipv4())
                                        .or_else(|| dp.addresses.first())
                                        .map(|ip| ip.to_string())
                                        .unwrap_or_default();
                                    if host.is_empty() {
                                        continue;
                                    }
                                    let is_trusted = trust.list().into_iter().any(|p| p.device_id == dp.device_id);
                                    let peer = NectarPeer {
                                        device_id: dp.device_id.clone(),
                                        display_name: dp.display_name,
                                        platform: NectarPlatform::Unknown,
                                        host,
                                        port: dp.quic_port,
                                        transport_label: if is_trusted {
                                            "QUIC mTLS · Trusted".to_string()
                                        } else {
                                            "NectarCast v2 · mDNS".to_string()
                                        },
                                        is_manual: false,
                                        protocol_version: dp.protocol_version,
                                        trusted: is_trusted,
                                        addresses: dp.addresses,
                                    };
                                    if let Ok(mut map) = peers_map.write() {
                                        map.insert(peer.device_id.clone(), peer);
                                    }
                                    let _ = tx_mdns.send(NectarEvent::PeersUpdated);
                                }
                            }
                        }
                    }
                }
            });
        }

        Ok(tcp_addr)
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
            transport_label: "Direct · TCP v1".to_string(),
            is_manual: true,
            protocol_version: 1,
            trusted: false,
            addresses: Vec::new(),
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
            .ok_or_else(|| "Play a YouTube Music track to cast via NectarCast".to_string())?;

        let mut items = vec![current_track.clone()];
        for t in queue {
            if t.yt_video_id.as_deref() != Some(video_id.as_str()) && t.yt_video_id.is_some() {
                items.push(t.clone());
            }
            if items.len() >= 30 {
                break;
            }
        }

        // Try NectarCast v2 QUIC mTLS when peer is v2 & trusted
        if peer.protocol_version >= 2 {
            if let Some(trusted) = self.trust_store.list().into_iter().find(|p| p.device_id == peer.device_id) {
                let node_opt = self.quic_node.read().ok().and_then(|g| g.clone());
                if let Some(node) = node_opt {
                    let tracks_v2: Vec<QueueTrack> = items
                        .iter()
                        .map(|t| QueueTrack {
                            video_id: t.yt_video_id.clone().unwrap_or_default(),
                            title: t.title.clone(),
                            artists: vec![t.artist.clone()],
                            duration_sec: t.duration_ms / 1000,
                            thumbnail_url: t.art_uri.clone(),
                        })
                        .collect();

                    let mut candidates: Vec<CandidatePath> = peer
                        .addresses
                        .iter()
                        .enumerate()
                        .map(|(i, ip)| CandidatePath {
                            label: if ip.is_ipv4() { "lan-v4".into() } else { "lan-v6".into() },
                            addr: SocketAddr::new(*ip, peer.port),
                            stagger: Duration::from_millis((i as u64) * 15),
                        })
                        .collect();
                    if candidates.is_empty() {
                        if let Ok(ip) = peer.host.parse::<IpAddr>() {
                            candidates.push(CandidatePath {
                                label: "direct".into(),
                                addr: SocketAddr::new(ip, peer.port),
                                stagger: Duration::ZERO,
                            });
                        }
                    }

                    if !candidates.is_empty() {
                        let (_label, mut session) =
                            race_quic_paths(&node, candidates, &trusted, Duration::from_secs(4))
                                .await
                                .map_err(|e| format!("QUIC handoff failed: {e}"))?;
                        let seq = self.transfer_seq.fetch_add(1, Ordering::Relaxed) + 1;
                        let frame = NectarFrame::new(
                            1,
                            seq,
                            FramePayload::Command(PlaybackCommand::Handoff {
                                tracks: tracks_v2,
                                start_index: 0,
                                position_ms,
                                auto_play: is_playing,
                            }),
                        );
                        session
                            .send_frame(&frame)
                            .await
                            .map_err(|e| format!("QUIC send failed: {e}"))?;
                        return Ok(());
                    }
                }
            }
        }

        // Legacy v1 TCP JSON fallback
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

async fn handle_quic_session(mut session: QuicSession, tx: mpsc::UnboundedSender<NectarEvent>) {
    let peer_name = session.peer().display_name.clone();
    let dgram_conn = session.connection();
    let dgram_task = tokio::spawn(async move {
        let mut dgram_seq: u64 = 1;
        while let Ok(bytes) = dgram_conn.read_datagram().await {
            if let Ok(pkt) = NectarFrame::decode_cbor(&bytes) {
                if let FramePayload::ClockPing { t1_us } = pkt.payload {
                    let t2_us = now_monotonic_us();
                    let t3_us = now_monotonic_us();
                    let pong = NectarFrame::new(
                        1,
                        dgram_seq,
                        FramePayload::ClockPong { t1_us, t2_us, t3_us },
                    );
                    dgram_seq += 1;
                    if let Ok(encoded) = pong.encode_cbor() {
                        let _ = dgram_conn.send_datagram(encoded.into());
                    }
                }
            }
        }
    });

    while let Ok(frame) = session.recv_frame().await {
        match frame.payload {
            FramePayload::Command(cmd) => match cmd {
                PlaybackCommand::Handoff {
                    tracks,
                    start_index,
                    position_ms,
                    auto_play,
                } => {
                    let converted: Vec<Track> = tracks
                        .into_iter()
                        .filter_map(|qt| qt.sanitized())
                        .map(|qt| {
                            let artist = if qt.artists.is_empty() {
                                "YouTube Music".to_string()
                            } else {
                                qt.artists.join(", ")
                            };
                            Track {
                                id: stable_track_id(&qt.video_id),
                                title: qt.title,
                                artist,
                                album: "NectarCast".to_string(),
                                album_id: 0,
                                duration_ms: qt.duration_sec * 1000,
                                content_uri: Some(format!("yt://{}", qt.video_id)),
                                art_uri: qt.thumbnail_url,
                                palette_key: "midnight".to_string(),
                                codec_label: "NectarCast v2".to_string(),
                                is_lossless: false,
                                lyrics: Vec::new(),
                                yt_video_id: Some(qt.video_id),
                                synced_lyrics: Vec::new(),
                                motion_poster_url: None,
                            }
                        })
                        .collect();
                    let active_video_id = converted
                        .get(start_index)
                        .or_else(|| converted.first())
                        .and_then(|t| t.yt_video_id.clone())
                        .unwrap_or_default();
                    let _ = tx.send(NectarEvent::Handoff(IncomingHandoff {
                        controller_name: peer_name.clone(),
                        active_video_id,
                        position_ms,
                        is_playing: auto_play,
                        queue: converted,
                    }));
                }
                PlaybackCommand::Play => {
                    let _ = tx.send(NectarEvent::Command {
                        action: "play".into(),
                        position_ms: None,
                    });
                }
                PlaybackCommand::Pause => {
                    let _ = tx.send(NectarEvent::Command {
                        action: "pause".into(),
                        position_ms: None,
                    });
                }
                PlaybackCommand::Stop => {
                    let _ = tx.send(NectarEvent::Released);
                }
                PlaybackCommand::Next => {
                    let _ = tx.send(NectarEvent::Command {
                        action: "next".into(),
                        position_ms: None,
                    });
                }
                PlaybackCommand::Prev => {
                    let _ = tx.send(NectarEvent::Command {
                        action: "previous".into(),
                        position_ms: None,
                    });
                }
                PlaybackCommand::Seek { position_ms } => {
                    let _ = tx.send(NectarEvent::Command {
                        action: "seek".into(),
                        position_ms: Some(position_ms),
                    });
                }
                _ => {}
            },
            _ => {}
        }
        let ack = NectarFrame::new(frame.epoch, frame.seq, FramePayload::Ack { seq: frame.seq });
        let _ = session.send_frame(&ack).await;
    }

    dgram_task.abort();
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
