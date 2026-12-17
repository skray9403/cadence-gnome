use cadence_dsp::{CadenceDspConfig, CadenceDspProcessor};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// Maximum buffered interleaved stereo f32 samples (~1.5s @ 48 kHz stereo).
const MAX_RING_SAMPLES: usize = 48_000 * 2 * 3 / 2;
/// HTTP byte-range read-ahead chunk size (256 KiB).
const HTTP_CHUNK_SIZE: usize = 256 * 1024;

enum AudioCommand {
    PlayUri(String),
    SeekMs(u64),
}

struct SharedAudioState {
    ring: Mutex<VecDeque<f32>>,
    playing: AtomicBool,
    position_ms: AtomicU64,
    duration_ms: AtomicU64,
    volume_bits: AtomicU64,
    output_sample_rate: AtomicU64,
    dsp: Mutex<CadenceDspProcessor>,
    dsp_config: Mutex<CadenceDspConfig>,
    usb_bit_perfect: Mutex<bool>,
}

/// Pure-Rust Symphonia + native PipeWire (`cpal`) playback engine with 64-bit CadenceDspProcessor.
#[derive(Clone)]
pub struct CadenceAudioEngine {
    cmd_tx: Sender<AudioCommand>,
    shared: Arc<SharedAudioState>,
}

impl CadenceAudioEngine {
    pub fn new(initial_dsp: CadenceDspConfig) -> Result<Self, String> {
        let mut proc = CadenceDspProcessor::new(48_000.0);
        proc.apply_config(&initial_dsp, false);

        let shared = Arc::new(SharedAudioState {
            ring: Mutex::new(VecDeque::with_capacity(MAX_RING_SAMPLES / 2)),
            playing: AtomicBool::new(false),
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            volume_bits: AtomicU64::new(1.0_f64.to_bits()),
            output_sample_rate: AtomicU64::new(48_000),
            dsp: Mutex::new(proc),
            dsp_config: Mutex::new(initial_dsp),
            usb_bit_perfect: Mutex::new(false),
        });

        let (cmd_tx, cmd_rx) = mpsc::channel::<AudioCommand>();
        let shared_thread = shared.clone();

        std::thread::Builder::new()
            .name("cadence-symphonia-pw".to_string())
            .spawn(move || audio_worker_loop(cmd_rx, shared_thread))
            .map_err(|e| format!("Failed to spawn audio thread: {e}"))?;

        Ok(Self { cmd_tx, shared })
    }

    pub fn play_uri(&self, uri: &str) {
        self.shared.playing.store(true, Ordering::SeqCst);
        self.shared.position_ms.store(0, Ordering::SeqCst);
        self.shared.duration_ms.store(0, Ordering::SeqCst);
        if let Ok(mut ring) = self.shared.ring.lock() {
            ring.clear();
        }
        if let Ok(mut proc) = self.shared.dsp.lock() {
            proc.flush();
        }
        let _ = self.cmd_tx.send(AudioCommand::PlayUri(uri.to_string()));
    }

    pub fn set_playing(&self, playing: bool) {
        self.shared.playing.store(playing, Ordering::SeqCst);
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub fn seek_ms(&self, pos_ms: u64) {
        self.shared.position_ms.store(pos_ms, Ordering::SeqCst);
        if let Ok(mut ring) = self.shared.ring.lock() {
            ring.clear();
        }
        let _ = self.cmd_tx.send(AudioCommand::SeekMs(pos_ms));
    }

    pub fn position_and_duration_ms(&self) -> (u64, u64) {
        (
            self.shared.position_ms.load(Ordering::Relaxed),
            self.shared.duration_ms.load(Ordering::Relaxed),
        )
    }

    #[allow(dead_code)]
    pub fn set_volume(&self, vol: f64) {
        self.shared
            .volume_bits
            .store(vol.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
    }

    pub fn set_dsp_config(&self, cfg: &CadenceDspConfig) {
        let usb = self
            .shared
            .usb_bit_perfect
            .lock()
            .map(|b| *b)
            .unwrap_or(false);
        if let Ok(mut guard) = self.shared.dsp_config.lock() {
            *guard = cfg.clone();
        }
        if let Ok(mut proc) = self.shared.dsp.lock() {
            proc.apply_config(cfg, usb);
        }
    }

    pub fn set_usb_bit_perfect(&self, active: bool) {
        if let Ok(mut guard) = self.shared.usb_bit_perfect.lock() {
            *guard = active;
        }
        if let (Ok(cfg), Ok(mut proc)) =
            (self.shared.dsp_config.lock(), self.shared.dsp.lock())
        {
            proc.apply_config(&cfg, active);
        }
    }

    #[allow(dead_code)]
    pub fn last_rms_db(&self) -> f32 {
        self.shared
            .dsp
            .lock()
            .map(|p| p.last_rms_db)
            .unwrap_or(-60.0)
    }
}

/// Prefer native PipeWire host on Linux, falling back to platform default (ALSA).
fn select_audio_host() -> cpal::Host {
    #[cfg(target_os = "linux")]
    {
        if let Ok(pw_host) = cpal::host_from_id(cpal::HostId::PipeWire) {
            if pw_host.default_output_device().is_some() {
                tracing::info!("CadenceAudioEngine: using native PipeWire host");
                return pw_host;
            }
        }
    }
    tracing::info!("CadenceAudioEngine: falling back to default CPAL host");
    cpal::default_host()
}

fn open_output_stream(
    host: &cpal::Host,
    preferred_rate: u32,
    shared: Arc<SharedAudioState>,
) -> Result<(cpal::Stream, u32), String> {
    let device = host
        .default_output_device()
        .ok_or_else(|| "No default audio output device available".to_string())?;
    let default_cfg = device
        .default_output_config()
        .map_err(|e| format!("Failed to query default output config: {e}"))?;

    let target_rate = if preferred_rate >= 8_000 && preferred_rate <= 384_000 {
        preferred_rate
    } else {
        default_cfg.sample_rate()
    };

    let mut chosen_rate = target_rate;
    let stream_cfg = cpal::StreamConfig {
        channels: 2,
        sample_rate: target_rate,
        buffer_size: cpal::BufferSize::Default,
    };

    let build = |cfg: cpal::StreamConfig, st: Arc<SharedAudioState>| {
        let rate_f64 = cfg.sample_rate as f64;
        let channels = cfg.channels as usize;
        device.build_output_stream(
            cfg,
            move |output: &mut [f32], _: &cpal::OutputCallbackInfo| {
                if !st.playing.load(Ordering::Relaxed) {
                    output.fill(0.0);
                    return;
                }
                let vol = f64::from_bits(st.volume_bits.load(Ordering::Relaxed)) as f32;
                let mut frames_written = 0usize;
                if let Ok(mut ring) = st.ring.try_lock() {
                    for out_frame in output.chunks_exact_mut(channels) {
                        if ring.len() >= 2 {
                            let l = ring.pop_front().unwrap_or(0.0) * vol;
                            let r = ring.pop_front().unwrap_or(0.0) * vol;
                            out_frame[0] = l;
                            if channels > 1 {
                                out_frame[1] = r;
                            }
                            for ch in out_frame.iter_mut().skip(2) {
                                *ch = 0.0;
                            }
                            frames_written += 1;
                        } else {
                            out_frame.fill(0.0);
                        }
                    }
                } else {
                    output.fill(0.0);
                }
                if frames_written > 0 && rate_f64 > 0.0 {
                    let delta_ms = ((frames_written as f64 / rate_f64) * 1000.0) as u64;
                    if delta_ms > 0 {
                        st.position_ms.fetch_add(delta_ms, Ordering::Relaxed);
                    }
                }
            },
            move |err| {
                tracing::warn!("PipeWire/CPAL output stream error: {err}");
            },
            None,
        )
    };

    let stream = match build(stream_cfg, shared.clone()) {
        Ok(s) => s,
        Err(_) => {
            chosen_rate = default_cfg.sample_rate();
            let fallback_cfg = cpal::StreamConfig {
                channels: 2,
                sample_rate: chosen_rate,
                buffer_size: cpal::BufferSize::Default,
            };
            build(fallback_cfg, shared.clone())
                .map_err(|e| format!("Failed to open audio output stream: {e}"))?
        }
    };

    stream
        .play()
        .map_err(|e| format!("Failed to start PipeWire/CPAL output stream: {e}"))?;
    shared
        .output_sample_rate
        .store(chosen_rate as u64, Ordering::SeqCst);
    if let Ok(mut proc) = shared.dsp.lock() {
        proc.set_sample_rate(chosen_rate as f64);
    }
    Ok((stream, chosen_rate))
}

fn audio_worker_loop(cmd_rx: Receiver<AudioCommand>, shared: Arc<SharedAudioState>) {
    let host = select_audio_host();
    let http_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("audio http runtime");
    let http_client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) Cadence/0.1")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let mut active_stream: Option<(cpal::Stream, u32)> = None;
    let mut pending_cmd: Option<AudioCommand> = None;

    loop {
        let cmd = match pending_cmd.take() {
            Some(c) => c,
            None => match cmd_rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            },
        };

        let uri = match cmd {
            AudioCommand::PlayUri(u) => u,
            AudioCommand::SeekMs(_) => continue,
        };

        let (source, hint) = match open_media_source(&uri, &http_client, http_rt.handle()) {
            Ok(pair) => pair,
            Err(e) => {
                tracing::warn!("Failed to open media source {uri}: {e}");
                shared.playing.store(false, Ordering::SeqCst);
                continue;
            }
        };

        let mss = MediaSourceStream::new(source, Default::default());
        let probed = match symphonia::default::get_probe().format(
            &hint,
            mss,
            &FormatOptions {
                enable_gapless: true,
                ..Default::default()
            },
            &MetadataOptions::default(),
        ) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("Symphonia probe failed for {uri}: {e}");
                shared.playing.store(false, Ordering::SeqCst);
                continue;
            }
        };

        let mut format = probed.format;
        let track = match format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .cloned()
        {
            Some(t) => t,
            None => {
                tracing::warn!("No decodable audio track found in {uri}");
                shared.playing.store(false, Ordering::SeqCst);
                continue;
            }
        };

        let track_id = track.id;
        let src_rate = track.codec_params.sample_rate.unwrap_or(48_000);
        let time_base = track.codec_params.time_base;
        if let (Some(n_frames), Some(tb)) = (track.codec_params.n_frames, time_base) {
            let t = tb.calc_time(n_frames);
            let dur_ms = t.seconds * 1000 + (t.frac * 1000.0) as u64;
            shared.duration_ms.store(dur_ms, Ordering::SeqCst);
        }

        let mut decoder = match symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
        {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!("Symphonia decoder init failed: {e}");
                shared.playing.store(false, Ordering::SeqCst);
                continue;
            }
        };

        // Re-open PipeWire stream if sample rate changed (supports native rate switching)
        let need_reopen = active_stream
            .as_ref()
            .map(|(_, rate)| *rate != src_rate)
            .unwrap_or(true);
        if need_reopen {
            active_stream = None;
            match open_output_stream(&host, src_rate, shared.clone()) {
                Ok(pair) => active_stream = Some(pair),
                Err(e) => {
                    tracing::error!("{e}");
                    shared.playing.store(false, Ordering::SeqCst);
                    continue;
                }
            }
        }
        let out_rate = active_stream.as_ref().map(|(_, r)| *r).unwrap_or(48_000);

        let mut sample_buf: Option<SampleBuffer<f32>> = None;
        let mut stereo_scratch: Vec<f32> = Vec::with_capacity(8192);
        let mut resampled_scratch: Vec<f32> = Vec::with_capacity(8192);

        'decode: loop {
            // Drain any pending commands without blocking
            while let Ok(next_cmd) = cmd_rx.try_recv() {
                match next_cmd {
                    AudioCommand::PlayUri(new_uri) => {
                        pending_cmd = Some(AudioCommand::PlayUri(new_uri));
                        break 'decode;
                    }
                    AudioCommand::SeekMs(ms) => {
                        let target = Time::new(ms / 1000, (ms % 1000) as f64 / 1000.0);
                        if format
                            .seek(
                                SeekMode::Coarse,
                                SeekTo::Time {
                                    time: target,
                                    track_id: Some(track_id),
                                },
                            )
                            .is_ok()
                        {
                            decoder.reset();
                            if let Ok(mut ring) = shared.ring.lock() {
                                ring.clear();
                            }
                            if let Ok(mut proc) = shared.dsp.lock() {
                                proc.flush();
                            }
                            shared.position_ms.store(ms, Ordering::SeqCst);
                        }
                    }
                }
            }

            // Backpressure: sleep briefly while ring buffer is full or paused
            loop {
                let ring_len = shared.ring.lock().map(|r| r.len()).unwrap_or(0);
                if ring_len < MAX_RING_SAMPLES && shared.playing.load(Ordering::Relaxed) {
                    break;
                }
                if let Ok(next_cmd) = cmd_rx.recv_timeout(Duration::from_millis(20)) {
                    match next_cmd {
                        AudioCommand::PlayUri(new_uri) => {
                            pending_cmd = Some(AudioCommand::PlayUri(new_uri));
                            break 'decode;
                        }
                        AudioCommand::SeekMs(ms) => {
                            let target = Time::new(ms / 1000, (ms % 1000) as f64 / 1000.0);
                            if format
                                .seek(
                                    SeekMode::Coarse,
                                    SeekTo::Time {
                                        time: target,
                                        track_id: Some(track_id),
                                    },
                                )
                                .is_ok()
                            {
                                decoder.reset();
                                if let Ok(mut ring) = shared.ring.lock() {
                                    ring.clear();
                                }
                                shared.position_ms.store(ms, Ordering::SeqCst);
                            }
                        }
                    }
                }
            }

            let packet = match format.next_packet() {
                Ok(p) => p,
                Err(SymphoniaError::IoError(err))
                    if err.kind() == io::ErrorKind::UnexpectedEof =>
                {
                    // End of track: wait for ring buffer to drain
                    while shared.ring.lock().map(|r| !r.is_empty()).unwrap_or(false) {
                        if let Ok(next_cmd) = cmd_rx.recv_timeout(Duration::from_millis(25)) {
                            if let AudioCommand::PlayUri(new_uri) = next_cmd {
                                pending_cmd = Some(AudioCommand::PlayUri(new_uri));
                                break 'decode;
                            }
                        }
                    }
                    shared.playing.store(false, Ordering::SeqCst);
                    break 'decode;
                }
                Err(SymphoniaError::ResetRequired) => {
                    decoder.reset();
                    continue;
                }
                Err(e) => {
                    tracing::warn!("Symphonia packet read error: {e}");
                    break 'decode;
                }
            };

            if packet.track_id() != track_id {
                continue;
            }

            let decoded = match decoder.decode(&packet) {
                Ok(buf) => buf,
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(_) => break 'decode,
            };

            let spec = *decoded.spec();
            let channels = spec.channels.count().max(1);
            let sbuf = sample_buf.get_or_insert_with(|| {
                SampleBuffer::<f32>::new(decoded.capacity() as u64, spec)
            });
            sbuf.copy_interleaved_ref(decoded);
            let samples = sbuf.samples();

            stereo_scratch.clear();
            if channels == 2 {
                stereo_scratch.extend_from_slice(samples);
            } else if channels == 1 {
                for &s in samples {
                    stereo_scratch.push(s);
                    stereo_scratch.push(s);
                }
            } else {
                for frame in samples.chunks_exact(channels) {
                    stereo_scratch.push(frame[0]);
                    stereo_scratch.push(frame[1]);
                }
            }

            let pcm: &mut [f32] = if spec.rate != out_rate && spec.rate > 0 {
                linear_resample_stereo(&stereo_scratch, spec.rate, out_rate, &mut resampled_scratch);
                &mut resampled_scratch
            } else {
                &mut stereo_scratch
            };

            if let Ok(mut proc) = shared.dsp.lock() {
                proc.process_interleaved_f32(pcm);
            }

            if let Ok(mut ring) = shared.ring.lock() {
                ring.extend(pcm.iter().copied());
            }
        }
    }
}

fn linear_resample_stereo(src: &[f32], src_rate: u32, dst_rate: u32, dst: &mut Vec<f32>) {
    dst.clear();
    let src_frames = src.len() / 2;
    if src_frames == 0 {
        return;
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let dst_frames = ((src_frames as f64) / ratio).round().max(1.0) as usize;
    dst.reserve(dst_frames * 2);
    for i in 0..dst_frames {
        let pos = i as f64 * ratio;
        let idx = (pos as usize).min(src_frames - 1);
        let next = (idx + 1).min(src_frames - 1);
        let frac = (pos - idx as f64) as f32;
        let l = src[idx * 2] * (1.0 - frac) + src[next * 2] * frac;
        let r = src[idx * 2 + 1] * (1.0 - frac) + src[next * 2 + 1] * frac;
        dst.push(l);
        dst.push(r);
    }
}

fn open_media_source(
    uri: &str,
    client: &reqwest::Client,
    handle: &tokio::runtime::Handle,
) -> Result<(Box<dyn MediaSource>, Hint), String> {
    let mut hint = Hint::new();
    if uri.starts_with("http://") || uri.starts_with("https://") {
        if uri.contains("mime=audio%2Fmp4") || uri.contains("m4a") || uri.contains("mp4") {
            hint.with_extension("m4a");
        } else if uri.contains("webm") {
            hint.with_extension("webm");
        } else if uri.contains("mp3") {
            hint.with_extension("mp3");
        } else if uri.contains("flac") {
            hint.with_extension("flac");
        }
        let src = HttpRangeSource::new(uri.to_string(), client.clone(), handle.clone())?;
        Ok((Box::new(src), hint))
    } else {
        let path_str = uri
            .strip_prefix("file://")
            .map(|p| urlencoding::decode(p).map(|c| c.into_owned()).unwrap_or_else(|_| p.to_string()))
            .unwrap_or_else(|| uri.to_string());
        if let Some(ext) = std::path::Path::new(&path_str)
            .extension()
            .and_then(|e| e.to_str())
        {
            hint.with_extension(ext);
        }
        let file = File::open(&path_str).map_err(|e| format!("File open failed: {e}"))?;
        Ok((Box::new(file), hint))
    }
}

/// Seekable HTTP byte-range `MediaSource` with a 256 KiB read-ahead buffer.
struct HttpRangeSource {
    url: String,
    client: reqwest::Client,
    handle: tokio::runtime::Handle,
    len: Option<u64>,
    pos: u64,
    buf_start: u64,
    buf: Vec<u8>,
}

impl HttpRangeSource {
    fn new(
        url: String,
        client: reqwest::Client,
        handle: tokio::runtime::Handle,
    ) -> Result<Self, String> {
        let len = handle.block_on(async {
            if let Ok(resp) = client
                .get(&url)
                .header(reqwest::header::RANGE, "bytes=0-0")
                .send()
                .await
            {
                if let Some(cr) = resp
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                {
                    if let Some((_, total)) = cr.rsplit_once('/') {
                        if let Ok(n) = total.trim().parse::<u64>() {
                            return Some(n);
                        }
                    }
                }
                resp.content_length()
            } else {
                None
            }
        });

        Ok(Self {
            url,
            client,
            handle,
            len,
            pos: 0,
            buf_start: 0,
            buf: Vec::new(),
        })
    }

    fn fetch_chunk(&mut self, offset: u64) -> io::Result<()> {
        let end = match self.len {
            Some(total) if offset >= total => {
                self.buf_start = offset;
                self.buf.clear();
                return Ok(());
            }
            Some(total) => (offset + HTTP_CHUNK_SIZE as u64 - 1).min(total - 1),
            None => offset + HTTP_CHUNK_SIZE as u64 - 1,
        };
        let range_hdr = format!("bytes={offset}-{end}");
        let url = self.url.clone();
        let client = self.client.clone();

        let bytes = self
            .handle
            .block_on(async move {
                let resp = client
                    .get(&url)
                    .header(reqwest::header::RANGE, range_hdr)
                    .send()
                    .await
                    .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
                resp.bytes()
                    .await
                    .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))
            })?;

        self.buf_start = offset;
        self.buf.clear();
        self.buf.extend_from_slice(&bytes);
        Ok(())
    }
}

impl Read for HttpRangeSource {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if let Some(total) = self.len {
            if self.pos >= total {
                return Ok(0);
            }
        }
        let buf_end = self.buf_start + self.buf.len() as u64;
        if self.pos < self.buf_start || self.pos >= buf_end {
            self.fetch_chunk(self.pos)?;
        }
        if self.buf.is_empty() {
            return Ok(0);
        }
        let rel = (self.pos - self.buf_start) as usize;
        let avail = self.buf.len().saturating_sub(rel);
        let to_copy = avail.min(out.len());
        out[..to_copy].copy_from_slice(&self.buf[rel..rel + to_copy]);
        self.pos += to_copy as u64;
        Ok(to_copy)
    }
}

impl Seek for HttpRangeSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::Current(d) => self.pos as i64 + d,
            SeekFrom::End(d) => {
                let total = self.len.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::Unsupported, "unknown stream length")
                })?;
                total as i64 + d
            }
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "negative seek position",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

impl MediaSource for HttpRangeSource {
    fn is_seekable(&self) -> bool {
        self.len.is_some()
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}
