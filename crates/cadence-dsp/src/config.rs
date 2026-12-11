use serde::{Deserialize, Serialize};

pub const GRAPHIC_FREQS: [f64; 9] = [
    63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

pub const GRAPHIC_LABELS: [&str; 9] = [
    "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PeqFilterType {
    PK,
    LSC,
    HSC,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeqFilter {
    pub filter_type: PeqFilterType,
    pub freq_hz: f64,
    pub gain_db: f64,
    pub q: f64,
    pub enabled: bool,
}

impl Default for PeqFilter {
    fn default() -> Self {
        Self {
            filter_type: PeqFilterType::PK,
            freq_hz: 1000.0,
            gain_db: 0.0,
            q: 1.41,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CadenceDspConfig {
    pub enabled: bool,
    pub bypass_on_bit_perfect_usb: bool,
    pub bass_db: f32,
    pub treble_db: f32,
    pub clarity_enabled: bool,
    pub clarity_strength: f32,
    pub crossfeed_enabled: bool,
    pub crossfeed_strength: f32,
    pub equal_loudness_enabled: bool,
    pub equal_loudness_strength: f32,
    pub auto_preamp_enabled: bool,
    pub manual_preamp_db: f32,
    pub limiter_enabled: bool,
    pub channel_balance: f32,
    pub vocal_reduction_amount: f32,
    pub graphic_bands_db: Vec<f32>,
    pub peq_profile_name: Option<String>,
    pub peq_preamp_db: f32,
    pub peq_filters: Vec<PeqFilter>,
}

impl Default for CadenceDspConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bypass_on_bit_perfect_usb: true,
            bass_db: 0.0,
            treble_db: 0.0,
            clarity_enabled: false,
            clarity_strength: 0.45,
            crossfeed_enabled: false,
            crossfeed_strength: 0.45,
            equal_loudness_enabled: false,
            equal_loudness_strength: 0.65,
            auto_preamp_enabled: true,
            manual_preamp_db: 0.0,
            limiter_enabled: true,
            channel_balance: 0.0,
            vocal_reduction_amount: 0.0,
            graphic_bands_db: vec![0.0; 9],
            peq_profile_name: None,
            peq_preamp_db: 0.0,
            peq_filters: Vec::new(),
        }
    }
}

impl CadenceDspConfig {
    pub fn active_peq_count(&self) -> usize {
        self.peq_filters
            .iter()
            .filter(|f| f.enabled && f.gain_db.abs() > 0.05)
            .count()
    }

    pub fn effective_preamp_db(&self) -> f32 {
        if !self.auto_preamp_enabled {
            return self.manual_preamp_db + self.peq_preamp_db;
        }
        let mut max_boost = 0.0f64;
        if self.bass_db > 0.0 {
            max_boost += self.bass_db as f64;
        }
        if self.treble_db > 0.0 {
            max_boost = max_boost.max(self.treble_db as f64);
        }
        let geq_peak = self
            .graphic_bands_db
            .iter()
            .copied()
            .fold(0.0f32, f32::max) as f64;
        max_boost = max_boost.max(geq_peak);
        if self.clarity_enabled {
            max_boost += self.clarity_strength as f64 * 3.0;
        }
        if self.equal_loudness_enabled {
            max_boost += self.equal_loudness_strength as f64 * 4.5;
        }
        let peq_boost = self
            .peq_filters
            .iter()
            .filter(|f| f.enabled && f.gain_db > 0.0)
            .map(|f| f.gain_db)
            .fold(0.0f64, f64::max);
        let auto_headroom = -(max_boost + peq_boost * 0.65).clamp(0.0, 14.0);
        (auto_headroom + self.manual_preamp_db as f64 + self.peq_preamp_db as f64)
            .clamp(-18.0, 6.0) as f32
    }

    pub fn serialize(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn deserialize(raw: &str) -> Option<Self> {
        if raw.trim().is_empty() {
            return None;
        }
        serde_json::from_str(raw).ok()
    }
}
