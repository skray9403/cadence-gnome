use crate::config::{CadenceDspConfig, GRAPHIC_FREQS, PeqFilterType};
use crate::iso226::Iso226;
use std::f64::consts::PI;

#[derive(Debug, Clone)]
struct StereoBiquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    xl1: f64,
    xl2: f64,
    yl1: f64,
    yl2: f64,
    xr1: f64,
    xr2: f64,
    yr1: f64,
    yr2: f64,
}

impl StereoBiquad {
    fn new(kind: PeqFilterType, freq_hz: f64, gain_db: f64, q: f64, sample_rate: f64) -> Self {
        let safe_freq = freq_hz.clamp(18.0, (sample_rate * 0.46).max(100.0));
        let safe_q = q.clamp(0.1, 20.0);
        let a = 10.0_f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * safe_freq / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * safe_q);

        let (nb0, nb1, nb2, na0, na1, na2) = match kind {
            PeqFilterType::PK => (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            ),
            PeqFilterType::LSC => {
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                    (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                    (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                )
            }
            PeqFilterType::HSC => {
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                    (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                    (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                )
            }
        };

        let inv_a0 = 1.0 / na0;
        Self {
            b0: nb0 * inv_a0,
            b1: nb1 * inv_a0,
            b2: nb2 * inv_a0,
            a1: na1 * inv_a0,
            a2: na2 * inv_a0,
            xl1: 0.0,
            xl2: 0.0,
            yl1: 0.0,
            yl2: 0.0,
            xr1: 0.0,
            xr2: 0.0,
            yr1: 0.0,
            yr2: 0.0,
        }
    }

    #[inline]
    fn process_stereo(&mut self, xl: f64, xr: f64) -> (f64, f64) {
        let yl = self.b0 * xl + self.b1 * self.xl1 + self.b2 * self.xl2
            - self.a1 * self.yl1
            - self.a2 * self.yl2;
        self.xl2 = self.xl1;
        self.xl1 = xl;
        self.yl2 = self.yl1;
        self.yl1 = yl;

        let yr = self.b0 * xr + self.b1 * self.xr1 + self.b2 * self.xr2
            - self.a1 * self.yr1
            - self.a2 * self.yr2;
        self.xr2 = self.xr1;
        self.xr1 = xr;
        self.yr2 = self.yr1;
        self.yr1 = yr;
        (yl, yr)
    }

    fn reset(&mut self) {
        self.xl1 = 0.0;
        self.xl2 = 0.0;
        self.yl1 = 0.0;
        self.yl2 = 0.0;
        self.xr1 = 0.0;
        self.xr2 = 0.0;
        self.yr1 = 0.0;
        self.yr2 = 0.0;
    }
}

/// 64-bit floating-point in-pipeline DSP processor ported 1:1 from CadenceDspProcessor.kt.
#[derive(Debug, Clone)]
pub struct CadenceDspProcessor {
    sample_rate: f64,
    biquads: Vec<StereoBiquad>,
    smooth_coeff: f64,
    current_gain_l: f64,
    current_gain_r: f64,
    target_gain_l: f64,
    target_gain_r: f64,
    crossfeed_active: bool,
    crossfeed_mix: f64,
    crossfeed_lp_coeff: f64,
    cf_lp_l: f64,
    cf_lp_r: f64,
    clarity_dynamics: f64,
    env_fast: f64,
    env_slow: f64,
    vocal_reduction: f64,
    vocal_sub_lp: f64,
    limiter_enabled: bool,
    processing_enabled: bool,
    pub last_rms_db: f32,
}

impl CadenceDspProcessor {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sample_rate.max(8000.0);
        Self {
            sample_rate: sr,
            biquads: Vec::new(),
            smooth_coeff: 1.0 - (-1.0 / (0.010 * sr)).exp(),
            current_gain_l: 1.0,
            current_gain_r: 1.0,
            target_gain_l: 1.0,
            target_gain_r: 1.0,
            crossfeed_active: false,
            crossfeed_mix: 0.0,
            crossfeed_lp_coeff: 1.0 - (-2.0 * PI * 700.0 / sr).exp(),
            cf_lp_l: 0.0,
            cf_lp_r: 0.0,
            clarity_dynamics: 0.0,
            env_fast: 0.0,
            env_slow: 0.0,
            vocal_reduction: 0.0,
            vocal_sub_lp: 0.0,
            limiter_enabled: true,
            processing_enabled: false,
            last_rms_db: -60.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        let sr = sample_rate.max(8000.0);
        self.sample_rate = sr;
        self.smooth_coeff = 1.0 - (-1.0 / (0.010 * sr)).exp();
        self.crossfeed_lp_coeff = 1.0 - (-2.0 * PI * 700.0 / sr).exp();
    }

    pub fn apply_config(&mut self, cfg: &CadenceDspConfig, usb_bit_perfect_active: bool) {
        let bypass_usb = cfg.bypass_on_bit_perfect_usb && usb_bit_perfect_active;
        self.processing_enabled = cfg.enabled && !bypass_usb;
        if !self.processing_enabled {
            self.last_rms_db = -18.0;
            self.biquads.clear();
            self.crossfeed_active = false;
            self.clarity_dynamics = 0.0;
            self.vocal_reduction = 0.0;
            return;
        }

        let sr = self.sample_rate;
        let mut filters = Vec::new();
        let mut add = |kind: PeqFilterType, freq: f64, gain_db: f64, q: f64| {
            if gain_db.abs() < 0.05 {
                return;
            }
            filters.push(StereoBiquad::new(kind, freq, gain_db, q, sr));
        };

        // 1. AutoEQ / Squiglink PEQ
        for f in &cfg.peq_filters {
            if f.enabled {
                add(f.filter_type, f.freq_hz, f.gain_db, f.q);
            }
        }

        // 2. 9-Band Graphic EQ
        for (idx, db) in cfg.graphic_bands_db.iter().enumerate() {
            if idx < GRAPHIC_FREQS.len() {
                add(PeqFilterType::PK, GRAPHIC_FREQS[idx], *db as f64, 1.41);
            }
        }

        // 3. Bass & Treble tone shelves
        add(PeqFilterType::LSC, 95.0, cfg.bass_db as f64, 0.707);
        add(PeqFilterType::HSC, 8000.0, cfg.treble_db as f64, 0.707);

        // 4. Genuine ISO 226:2003 Equal-Loudness Contour (3-band fit)
        if cfg.equal_loudness_enabled && cfg.equal_loudness_strength > 0.02 {
            let s = (cfg.equal_loudness_strength as f64).clamp(0.0, 1.0);
            let sub_gain = (Iso226::compensation_db(55.0, 80.0, 55.0) * s).clamp(-6.0, 9.0);
            let mid_low_gain = (Iso226::compensation_db(180.0, 80.0, 55.0) * s * 0.55).clamp(-4.0, 5.0);
            let air_gain = (Iso226::compensation_db(10_000.0, 80.0, 55.0) * s * 0.75).clamp(-4.0, 6.0);
            add(PeqFilterType::LSC, 85.0, sub_gain, 0.65);
            add(PeqFilterType::PK, 180.0, mid_low_gain, 0.9);
            add(PeqFilterType::HSC, 9500.0, air_gain, 0.707);
        }

        // 5. Clarity & Air
        if cfg.clarity_enabled && cfg.clarity_strength > 0.02 {
            let s = (cfg.clarity_strength as f64).clamp(0.0, 1.0);
            add(PeqFilterType::PK, 2850.0, s * 2.2, 1.1);
            add(PeqFilterType::HSC, 11_500.0, s * 2.8, 0.707);
            self.clarity_dynamics = s * 0.14;
        } else {
            self.clarity_dynamics = 0.0;
        }

        self.biquads = filters;
        self.vocal_reduction = (cfg.vocal_reduction_amount as f64).clamp(0.0, 1.0);

        // 6. BS2B 700 Hz Crossfeed
        self.crossfeed_active = cfg.crossfeed_enabled && cfg.crossfeed_strength > 0.02;
        self.crossfeed_mix = (cfg.crossfeed_strength as f64).clamp(0.0, 1.0) * 0.34;

        // 7. Auto Preamp + Manual Preamp + L/R Balance
        let preamp_lin = 10.0_f64.powf(cfg.effective_preamp_db() as f64 / 20.0);
        let bal = (cfg.channel_balance as f64).clamp(-1.0, 1.0);
        let bal_l = if bal > 0.0 { (1.0 - bal).max(0.0) } else { 1.0 };
        let bal_r = if bal < 0.0 { (1.0 + bal).max(0.0) } else { 1.0 };
        self.target_gain_l = preamp_lin * bal_l;
        self.target_gain_r = preamp_lin * bal_r;
        self.limiter_enabled = cfg.limiter_enabled;
    }

    pub fn is_processing_enabled(&self) -> bool {
        self.processing_enabled
    }

    /// Processes interleaved stereo `f32` PCM samples in-place. Zero-touch pass-through when disabled.
    pub fn process_interleaved_f32(&mut self, samples: &mut [f32]) {
        if !self.processing_enabled || samples.len() < 2 {
            return;
        }
        let mut rms_sum_sq = 0.0f64;
        let mut frames = 0usize;

        for pair in samples.chunks_exact_mut(2) {
            let (l, r) = self.process_frame(pair[0] as f64, pair[1] as f64);
            rms_sum_sq += 0.5 * (l * l + r * r);
            frames += 1;
            pair[0] = l as f32;
            pair[1] = r as f32;
        }

        if frames > 0 {
            let rms = (rms_sum_sq / frames as f64).sqrt().max(1e-6);
            self.last_rms_db = (20.0 * rms.log10()) as f32;
        }
    }

    #[inline]
    fn process_frame(&mut self, in_l: f64, in_r: f64) -> (f64, f64) {
        self.current_gain_l += (self.target_gain_l - self.current_gain_l) * self.smooth_coeff;
        self.current_gain_r += (self.target_gain_r - self.current_gain_r) * self.smooth_coeff;

        let mut l = in_l * self.current_gain_l;
        let mut r = in_r * self.current_gain_r;

        for bq in &mut self.biquads {
            let (nl, nr) = bq.process_stereo(l, r);
            l = nl;
            r = nr;
        }

        if self.clarity_dynamics > 0.0 {
            let mag = 0.5 * (l.abs() + r.abs());
            self.env_fast += (mag - self.env_fast) * 0.025;
            self.env_slow += (mag - self.env_slow) * 0.0012;
            let transient = (self.env_fast - self.env_slow).clamp(0.0, 0.35);
            let lift = 1.0 + transient * self.clarity_dynamics * 2.0;
            l *= lift;
            r *= lift;
        }

        // Apple Music Sing-style mid-side center vocal attenuation (keeps sub-bass <220Hz intact)
        if self.vocal_reduction > 0.01 {
            let mid = 0.5 * (l + r);
            let side = 0.5 * (l - r);
            self.vocal_sub_lp += (mid - self.vocal_sub_lp) * 0.028;
            let vocal_mid = mid - self.vocal_sub_lp;
            let reduced_mid = self.vocal_sub_lp + vocal_mid * (1.0 - self.vocal_reduction * 0.88);
            l = reduced_mid + side;
            r = reduced_mid - side;
        }

        // BS2B 700 Hz crossfeed
        if self.crossfeed_active {
            self.cf_lp_l += (l - self.cf_lp_l) * self.crossfeed_lp_coeff;
            self.cf_lp_r += (r - self.cf_lp_r) * self.crossfeed_lp_coeff;
            let norm = 1.0 / (1.0 + self.crossfeed_mix);
            let nl = (l + self.cf_lp_r * self.crossfeed_mix) * norm;
            let nr = (r + self.cf_lp_l * self.crossfeed_mix) * norm;
            l = nl;
            r = nr;
        }

        // Transparent soft-clip limiter (-0.5 dBFS ceiling)
        if self.limiter_enabled {
            l = soft_limit(l);
            r = soft_limit(r);
        }

        (l, r)
    }

    pub fn flush(&mut self) {
        for bq in &mut self.biquads {
            bq.reset();
        }
        self.cf_lp_l = 0.0;
        self.cf_lp_r = 0.0;
        self.env_fast = 0.0;
        self.env_slow = 0.0;
        self.vocal_sub_lp = 0.0;
    }
}

#[inline]
fn soft_limit(x: f64) -> f64 {
    const THRESHOLD: f64 = 0.88;
    let ax = x.abs();
    if ax <= THRESHOLD {
        return x;
    }
    let sign = if x >= 0.0 { 1.0 } else { -1.0 };
    let excess = (ax - THRESHOLD) / (1.0 - THRESHOLD);
    sign * (THRESHOLD + (1.0 - THRESHOLD) * 0.55 * excess.tanh())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autoeq::AutoEqParser;

    #[test]
    fn autoeq_parser_extracts_preamp_and_filters() {
        let raw = r#"
# Moondrop Space Travel 2 Harman
Preamp: -4.2 dB
Filter 1: ON LSC Fc 105 Hz Gain 3.5 dB Q 0.70
Filter 2: ON PK Fc 2500 Hz Gain -2.1 dB Q 1.80
Filter 3: OFF HSC Fc 10000 Hz Gain 1.0 dB Q 0.71
"#;
        let parsed = AutoEqParser::parse(raw, "Fallback").unwrap();
        assert_eq!(parsed.name, "Moondrop Space Travel 2 Harman");
        assert!((parsed.preamp_db - (-4.2)).abs() < 0.01);
        assert_eq!(parsed.filters.len(), 3);
        assert_eq!(parsed.filters[0].filter_type, PeqFilterType::LSC);
        assert!(!parsed.filters[2].enabled);
    }

    #[test]
    fn bit_perfect_usb_bypasses_dsp_zero_touch() {
        let mut proc = CadenceDspProcessor::new(48_000.0);
        let mut cfg = CadenceDspConfig::default();
        cfg.enabled = true;
        cfg.bass_db = 6.0;
        cfg.bypass_on_bit_perfect_usb = true;
        proc.apply_config(&cfg, true);
        assert!(!proc.is_processing_enabled());

        let orig = [0.25f32, -0.5, 0.1, -0.2];
        let mut buf = orig;
        proc.process_interleaved_f32(&mut buf);
        assert_eq!(buf, orig);
    }

    #[test]
    fn dsp_processes_and_limits_without_nan() {
        let mut proc = CadenceDspProcessor::new(48_000.0);
        let mut cfg = CadenceDspConfig::default();
        cfg.enabled = true;
        cfg.bass_db = 4.0;
        cfg.clarity_enabled = true;
        cfg.crossfeed_enabled = true;
        cfg.equal_loudness_enabled = true;
        cfg.vocal_reduction_amount = 0.5;
        proc.apply_config(&cfg, false);

        let mut buf = vec![0.0f32; 960];
        for (i, s) in buf.iter_mut().enumerate() {
            *s = ((i as f32) * 0.08).sin() * 0.8;
        }
        proc.process_interleaved_f32(&mut buf);
        assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        assert!(proc.last_rms_db > -60.0);
    }
}
