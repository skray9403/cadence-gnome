use crate::config::{PeqFilter, PeqFilterType};
use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedProfile {
    pub name: String,
    pub preamp_db: f32,
    pub filters: Vec<PeqFilter>,
}

pub struct AutoEqParser;

impl AutoEqParser {
    pub fn parse(raw_text: &str, fallback_name: &str) -> Option<ParsedProfile> {
        static PREAMP_RE: OnceLock<Regex> = OnceLock::new();
        static FILTER_RE: OnceLock<Regex> = OnceLock::new();

        let preamp_re = PREAMP_RE.get_or_init(|| {
            Regex::new(r"(?i)Preamp:\s*([+-]?\d+(?:\.\d+)?)\s*dB").unwrap()
        });
        let filter_re = FILTER_RE.get_or_init(|| {
            Regex::new(
                r"(?i)Filter\s+\d+:\s*(ON|OFF)\s+(PK|LSC|HSC|LS|HS)\s+Fc\s+(\d+(?:\.\d+)?)\s*Hz\s+Gain\s+([+-]?\d+(?:\.\d+)?)\s*dB(?:\s+Q\s+(\d+(?:\.\d+)?))?",
            )
            .unwrap()
        });

        let preamp = preamp_re
            .captures(raw_text)
            .and_then(|c| c[1].parse::<f32>().ok())
            .unwrap_or(0.0);

        let filters: Vec<PeqFilter> = filter_re
            .captures_iter(raw_text)
            .filter_map(|m| {
                let enabled = m[1].eq_ignore_ascii_case("ON");
                let filter_type = match m[2].to_uppercase().as_str() {
                    "LSC" | "LS" => PeqFilterType::LSC,
                    "HSC" | "HS" => PeqFilterType::HSC,
                    _ => PeqFilterType::PK,
                };
                let freq_hz = m[3].parse::<f64>().ok()?.clamp(20.0, 20_000.0);
                let gain_db = m[4].parse::<f64>().ok()?.clamp(-24.0, 24.0);
                let q = m
                    .get(5)
                    .and_then(|g| g.as_str().parse::<f64>().ok())
                    .map(|v| v.clamp(0.1, 20.0))
                    .unwrap_or(0.707);
                Some(PeqFilter {
                    filter_type,
                    freq_hz,
                    gain_db,
                    q,
                    enabled,
                })
            })
            .collect();

        if filters.is_empty() {
            return None;
        }

        let name = raw_text
            .lines()
            .find(|l| l.trim_start().starts_with('#'))
            .map(|l| l.trim_start().trim_start_matches('#').trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_name)
            .to_string();

        Some(ParsedProfile {
            name,
            preamp_db: preamp.clamp(-18.0, 6.0),
            filters,
        })
    }
}
