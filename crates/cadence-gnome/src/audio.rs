use cadence_dsp::{CadenceDspConfig, CadenceDspProcessor};
use gstreamer as gst;
use gstreamer::prelude::*;
use std::sync::{Arc, Mutex};

/// Native GStreamer + PipeWire/ALSA playback engine with in-pipeline 64-bit CadenceDspProcessor.
#[derive(Clone)]
pub struct CadenceAudioEngine {
    pipeline: gst::Pipeline,
    playbin: gst::Element,
    dsp: Arc<Mutex<CadenceDspProcessor>>,
    dsp_config: Arc<Mutex<CadenceDspConfig>>,
    usb_bit_perfect: Arc<Mutex<bool>>,
}

impl CadenceAudioEngine {
    pub fn new(initial_dsp: CadenceDspConfig) -> Result<Self, String> {
        let pipeline = gst::Pipeline::with_name("cadence-audio-pipeline");
        let playbin = gst::ElementFactory::make("playbin3")
            .build()
            .or_else(|_| gst::ElementFactory::make("playbin").build())
            .map_err(|e| format!("GStreamer playbin unavailable: {e}"))?;

        let sink_bin = gst::Bin::with_name("cadence-dsp-sink-bin");
        let convert_in = gst::ElementFactory::make("audioconvert")
            .build()
            .map_err(|e| e.to_string())?;
        let capsfilter = gst::ElementFactory::make("capsfilter")
            .property(
                "caps",
                gst::Caps::builder("audio/x-raw")
                    .field("format", "F32LE")
                    .field("channels", 2i32)
                    .build(),
            )
            .build()
            .map_err(|e| e.to_string())?;
        let identity = gst::ElementFactory::make("identity")
            .name("cadence-dsp-probe")
            .build()
            .map_err(|e| e.to_string())?;
        let convert_out = gst::ElementFactory::make("audioconvert")
            .build()
            .map_err(|e| e.to_string())?;
        let sink = gst::ElementFactory::make("autoaudiosink")
            .build()
            .or_else(|_| gst::ElementFactory::make("pipewiresink").build())
            .map_err(|e| format!("No audio sink (autoaudiosink / pipewiresink) found: {e}"))?;

        sink_bin
            .add_many([&convert_in, &capsfilter, &identity, &convert_out, &sink])
            .map_err(|e| e.to_string())?;
        gst::Element::link_many([&convert_in, &capsfilter, &identity, &convert_out, &sink])
            .map_err(|e| e.to_string())?;

        let sink_pad = convert_in
            .static_pad("sink")
            .ok_or_else(|| "audioconvert missing sink pad".to_string())?;
        let ghost_pad = gst::GhostPad::builder_with_target(&sink_pad)
            .map_err(|e| e.to_string())?
            .build();
        sink_bin.add_pad(&ghost_pad).map_err(|e| e.to_string())?;

        let dsp = Arc::new(Mutex::new(CadenceDspProcessor::new(48_000.0)));
        if let Ok(mut proc) = dsp.lock() {
            proc.apply_config(&initial_dsp, false);
        }
        let dsp_config = Arc::new(Mutex::new(initial_dsp));
        let usb_bit_perfect = Arc::new(Mutex::new(false));

        // Attach zero-copy in-place PCM pad probe on `identity` src pad for 64-bit Cadence DSP
        let dsp_for_probe = dsp.clone();
        if let Some(src_pad) = identity.static_pad("src") {
            src_pad.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
                if let Some(caps) = pad.current_caps() {
                    if let Some(s) = caps.structure(0) {
                        if let Ok(rate) = s.get::<i32>("rate") {
                            if let Ok(mut proc) = dsp_for_probe.lock() {
                                proc.set_sample_rate(rate as f64);
                            }
                        }
                    }
                }
                if let Some(buf) = info.buffer_mut() {
                    let buf_mut = buf.make_mut();
                    if let Ok(mut map) = buf_mut.map_writable() {
                        let bytes = map.as_mut_slice();
                        if bytes.len() % 4 == 0 {
                            let samples: &mut [f32] = unsafe {
                                std::slice::from_raw_parts_mut(
                                    bytes.as_mut_ptr() as *mut f32,
                                    bytes.len() / 4,
                                )
                            };
                            if let Ok(mut proc) = dsp_for_probe.lock() {
                                proc.process_interleaved_f32(samples);
                            }
                        }
                    }
                }
                gst::PadProbeReturn::Ok
            });
        }

        playbin.set_property("audio-sink", &sink_bin);
        pipeline.add(&playbin).map_err(|e| e.to_string())?;

        Ok(Self {
            pipeline,
            playbin,
            dsp,
            dsp_config,
            usb_bit_perfect,
        })
    }

    pub fn play_uri(&self, uri: &str) {
        let _ = self.pipeline.set_state(gst::State::Ready);
        if let Ok(mut proc) = self.dsp.lock() {
            proc.flush();
        }
        self.playbin.set_property("uri", uri);
        let _ = self.pipeline.set_state(gst::State::Playing);
    }

    pub fn set_playing(&self, playing: bool) {
        let target = if playing {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        let _ = self.pipeline.set_state(target);
    }

    pub fn is_playing(&self) -> bool {
        matches!(self.pipeline.current_state(), gst::State::Playing)
    }

    pub fn seek_ms(&self, pos_ms: u64) {
        let _ = self.pipeline.seek_simple(
            gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
            gst::ClockTime::from_mseconds(pos_ms),
        );
    }

    pub fn position_and_duration_ms(&self) -> (u64, u64) {
        let pos = self
            .pipeline
            .query_position::<gst::ClockTime>()
            .map(|t| t.mseconds())
            .unwrap_or(0);
        let dur = self
            .pipeline
            .query_duration::<gst::ClockTime>()
            .map(|t| t.mseconds())
            .unwrap_or(0);
        (pos, dur)
    }

    #[allow(dead_code)]
    pub fn set_volume(&self, vol: f64) {
        self.playbin.set_property("volume", vol.clamp(0.0, 1.5));
    }

    pub fn set_dsp_config(&self, cfg: &CadenceDspConfig) {
        let usb = self.usb_bit_perfect.lock().map(|b| *b).unwrap_or(false);
        if let Ok(mut guard) = self.dsp_config.lock() {
            *guard = cfg.clone();
        }
        if let Ok(mut proc) = self.dsp.lock() {
            proc.apply_config(cfg, usb);
        }
    }

    pub fn set_usb_bit_perfect(&self, active: bool) {
        if let Ok(mut guard) = self.usb_bit_perfect.lock() {
            *guard = active;
        }
        if let (Ok(cfg), Ok(mut proc)) = (self.dsp_config.lock(), self.dsp.lock()) {
            proc.apply_config(&cfg, active);
        }
    }

    #[allow(dead_code)]
    pub fn last_rms_db(&self) -> f32 {
        self.dsp.lock().map(|p| p.last_rms_db).unwrap_or(-60.0)
    }
}
