/// Genuine ISO 226:2003 Equal-Loudness Contour table ported 1:1 from Cadence / SquigNative.
pub struct Iso226;

impl Iso226 {
    const FREQS: [f64; 29] = [
        20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0,
        200.0, 250.0, 315.0, 400.0, 500.0, 630.0, 800.0, 1000.0, 1250.0,
        1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0,
        10000.0, 12500.0,
    ];
    const ALPHA_F: [f64; 29] = [
        0.532, 0.506, 0.480, 0.455, 0.432, 0.409, 0.387, 0.367, 0.349, 0.330,
        0.315, 0.301, 0.288, 0.276, 0.267, 0.259, 0.253, 0.250, 0.246,
        0.244, 0.243, 0.243, 0.243, 0.242, 0.242, 0.245, 0.254, 0.271, 0.301,
    ];
    const L_U: [f64; 29] = [
        -31.6, -27.2, -23.0, -19.1, -15.9, -13.0, -10.3, -8.1, -6.2, -4.5,
        -3.1, -2.0, -1.1, -0.4, 0.0, 0.3, 0.5, 0.0, -2.7,
        -4.1, -1.0, 1.7, 2.5, 1.2, -2.1, -7.1, -11.2, -10.7, -3.1,
    ];
    const T_F: [f64; 29] = [
        78.5, 68.7, 59.5, 51.1, 44.0, 37.5, 31.5, 26.5, 22.1, 17.9,
        14.4, 11.4, 8.6, 6.2, 4.4, 3.0, 2.2, 2.4, 3.5,
        1.7, -1.3, -4.2, -6.0, -5.4, -1.5, 6.0, 12.6, 13.9, 12.3,
    ];

    fn spl_at_index(idx: usize, phon: f64) -> f64 {
        let af = Self::ALPHA_F[idx];
        let lu = Self::L_U[idx];
        let tf = Self::T_F[idx];
        let bf = 0.4 * 10.0_f64.powf(((tf + lu) / 10.0) - 9.0);
        let af_term = 4.47e-3 * (10.0_f64.powf(0.025 * phon) - 1.15) + bf.powf(af);
        (10.0 / af) * af_term.log10() - lu + 94.0
    }

    pub fn compensation_db(freq_hz: f64, reference_phon: f64, current_phon: f64) -> f64 {
        let f = freq_hz.clamp(Self::FREQS[0], Self::FREQS[Self::FREQS.len() - 1]);
        let log_f = f.ln();
        let idx_1k = 17usize;
        let ref_1k = Self::spl_at_index(idx_1k, reference_phon);
        let cur_1k = Self::spl_at_index(idx_1k, current_phon);

        let delta_at = |idx: usize| -> f64 {
            let d_ref = Self::spl_at_index(idx, reference_phon) - ref_1k;
            let d_cur = Self::spl_at_index(idx, current_phon) - cur_1k;
            d_cur - d_ref
        };

        for i in 0..Self::FREQS.len() - 1 {
            let lf0 = Self::FREQS[i].ln();
            let lf1 = Self::FREQS[i + 1].ln();
            if log_f >= lf0 && log_f <= lf1 {
                let t = (log_f - lf0) / (lf1 - lf0);
                return delta_at(i) * (1.0 - t) + delta_at(i + 1) * t;
            }
        }
        delta_at(Self::FREQS.len() - 1)
    }
}
