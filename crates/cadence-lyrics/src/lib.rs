use cadence_apple::AppleMusicMatcher;
use cadence_core::Track;
use cadence_innertube::InnerTubeClient;
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordTiming {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncedLyricLine {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    #[serde(default)]
    pub words: Vec<WordTiming>,
    #[serde(default)]
    pub romanization: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsDocument {
    pub lines: Vec<SyncedLyricLine>,
    pub source: String,
    #[serde(default)]
    pub offset_ms: i64,
    #[serde(default)]
    pub is_word_synced: bool,
    #[serde(default = "default_true")]
    pub is_synced: bool,
}

fn default_true() -> bool {
    true
}

impl LyricsDocument {
    pub fn active_line_index(&self, position_ms: u64) -> Option<usize> {
        if self.lines.is_empty() {
            return None;
        }
        let adj = (position_ms as i64 - self.offset_ms).max(0) as u64;
        self.lines
            .iter()
            .rposition(|l| l.start_ms <= adj + 300)
            .or(Some(0))
    }
}

pub struct LrcParser;

impl LrcParser {
    pub fn parse(raw: &str, source: &str, default_duration_ms: u64) -> Option<LyricsDocument> {
        if raw.trim().is_empty() {
            return None;
        }
        static LINE_TAG: OnceLock<Regex> = OnceLock::new();
        static WORD_TAG: OnceLock<Regex> = OnceLock::new();
        static OFFSET_TAG: OnceLock<Regex> = OnceLock::new();
        static META_TAG: OnceLock<Regex> = OnceLock::new();

        let line_re = LINE_TAG.get_or_init(|| Regex::new(r"\[(\d{1,3}):(\d{2})(?:[:.](\d{1,3}))?\]").unwrap());
        let word_re = WORD_TAG.get_or_init(|| Regex::new(r"<(\d{1,3}):(\d{2})(?:[:.](\d{1,3}))?>").unwrap());
        let offset_re = OFFSET_TAG.get_or_init(|| Regex::new(r"(?i)\[offset\s*:\s*([+-]?\d+)\s*\]").unwrap());
        let meta_re = META_TAG.get_or_init(|| Regex::new(r"^\[[a-zA-Z]{2,12}\s*:.*\]$").unwrap());

        let mut file_offset_ms = 0i64;
        let mut raw_entries: Vec<(u64, String, Vec<WordTiming>)> = Vec::new();

        for raw_line in raw.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(caps) = offset_re.captures(line) {
                file_offset_ms = caps[1].parse::<i64>().unwrap_or(0);
                continue;
            }
            let tags: Vec<_> = line_re.captures_iter(line).collect();
            if tags.is_empty() {
                if meta_re.is_match(line) {
                    continue;
                }
                continue;
            }
            let last_end = tags.last().unwrap().get(0).unwrap().end();
            let body = line[last_end..].trim();
            let words = Self::parse_enhanced_words(body, word_re);
            let clean_text = if !words.is_empty() {
                words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string()
            } else {
                word_re.replace_all(body, "").trim().to_string()
            };

            for tag in tags {
                let frac = tag.get(3).map(|m| m.as_str()).unwrap_or("");
                let ms = Self::to_ms(&tag[1], &tag[2], frac);
                raw_entries.push((ms, clean_text.clone(), words.clone()));
            }
        }

        if raw_entries.is_empty() {
            let plain: Vec<&str> = raw.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            if plain.is_empty() {
                return None;
            }
            let step = (default_duration_ms.max(30_000) / plain.len().max(1) as u64).max(1500);
            let lines = plain
                .into_iter()
                .enumerate()
                .map(|(i, txt)| SyncedLyricLine {
                    start_ms: i as u64 * step,
                    end_ms: (i as u64 + 1) * step,
                    text: txt.to_string(),
                    words: Vec::new(),
                    romanization: None,
                })
                .collect();
            return Some(LyricsDocument {
                lines,
                source: source.to_string(),
                offset_ms: 0,
                is_word_synced: false,
                is_synced: false,
            });
        }

        raw_entries.sort_by_key(|e| e.0);
        let mut has_word_sync = false;
        let len = raw_entries.len();
        let mut final_lines = Vec::with_capacity(len);
        for (idx, (start, text, words)) in raw_entries.iter().enumerate() {
            let next_start = raw_entries.get(idx + 1).map(|e| e.0).unwrap_or(start + 4500);
            let end = next_start.max(start + 600);
            let normalized_words = if !words.is_empty() {
                has_word_sync = true;
                words
                    .iter()
                    .enumerate()
                    .map(|(wi, w)| {
                        let w_end = words.get(wi + 1).map(|nw| nw.start_ms).unwrap_or(end);
                        WordTiming {
                            text: w.text.clone(),
                            start_ms: w.start_ms,
                            end_ms: w_end.max(w.start_ms + 80),
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            };
            final_lines.push(SyncedLyricLine {
                start_ms: *start,
                end_ms: end,
                text: if text.is_empty() { "• • •".into() } else { text.clone() },
                words: normalized_words,
                romanization: None,
            });
        }

        Some(LyricsDocument {
            lines: final_lines,
            source: source.to_string(),
            offset_ms: file_offset_ms,
            is_word_synced: has_word_sync,
            is_synced: true,
        })
    }

    pub fn parse_netease_yrc(raw: &str) -> Option<LyricsDocument> {
        static YRC_LINE: OnceLock<Regex> = OnceLock::new();
        static YRC_WORD: OnceLock<Regex> = OnceLock::new();
        let line_re = YRC_LINE.get_or_init(|| Regex::new(r"^\[(\d+),(\d+)\](.+)$").unwrap());
        let word_re = YRC_WORD.get_or_init(|| Regex::new(r"\((\d+),(\d+),\d+\)([^(]*)").unwrap());

        let mut lines = Vec::new();
        for raw_line in raw.lines() {
            let Some(caps) = line_re.captures(raw_line.trim()) else {
                continue;
            };
            let start = caps[1].parse::<u64>().ok()?;
            let dur = caps[2].parse::<u64>().unwrap_or(3000);
            let body = &caps[3];
            let words: Vec<WordTiming> = word_re
                .captures_iter(body)
                .filter_map(|wm| {
                    let ws = wm[1].parse::<u64>().ok()?;
                    let wd = wm[2].parse::<u64>().unwrap_or(250);
                    let wt = wm[3].to_string();
                    if wt.is_empty() {
                        None
                    } else {
                        Some(WordTiming {
                            text: wt,
                            start_ms: ws,
                            end_ms: ws + wd,
                        })
                    }
                })
                .collect();
            if words.is_empty() {
                continue;
            }
            let full_text = words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string();
            if full_text.is_empty() {
                continue;
            }
            lines.push(SyncedLyricLine {
                start_ms: start,
                end_ms: start + dur,
                text: full_text,
                words,
                romanization: None,
            });
        }
        if lines.is_empty() {
            return None;
        }
        Some(LyricsDocument {
            lines,
            source: "NetEase Word".to_string(),
            offset_ms: 0,
            is_word_synced: true,
            is_synced: true,
        })
    }

    pub fn export_lrc(doc: &LyricsDocument, title: &str, artist: &str) -> String {
        let mut out = String::new();
        out.push_str(&format!("[ti:{title}]\n[ar:{artist}]\n"));
        if doc.offset_ms != 0 {
            out.push_str(&format!("[offset:{}]\n", doc.offset_ms));
        }
        for line in &doc.lines {
            out.push_str(&Self::format_tag(line.start_ms, '[', ']'));
            if !line.words.is_empty() {
                for w in &line.words {
                    out.push_str(&Self::format_tag(w.start_ms, '<', '>'));
                    out.push_str(&w.text);
                }
                out.push('\n');
            } else {
                out.push_str(&line.text);
                out.push('\n');
            }
        }
        out
    }

    fn parse_enhanced_words(body: &str, word_re: &Regex) -> Vec<WordTiming> {
        let matches: Vec<_> = word_re.captures_iter(body).collect();
        if matches.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (i, m) in matches.iter().enumerate() {
            let frac = m.get(3).map(|x| x.as_str()).unwrap_or("");
            let start = Self::to_ms(&m[1], &m[2], frac);
            let text_start = m.get(0).unwrap().end();
            let text_end = matches
                .get(i + 1)
                .map(|nm| nm.get(0).unwrap().start())
                .unwrap_or(body.len());
            let chunk = &body[text_start..text_end];
            if !chunk.is_empty() {
                out.push(WordTiming {
                    text: chunk.to_string(),
                    start_ms: start,
                    end_ms: start + 300,
                });
            }
        }
        out
    }

    fn to_ms(min_s: &str, sec_s: &str, frac_s: &str) -> u64 {
        let min = min_s.parse::<u64>().unwrap_or(0);
        let sec = sec_s.parse::<u64>().unwrap_or(0);
        let frac = match frac_s.len() {
            0 => 0,
            1 => frac_s.parse::<u64>().unwrap_or(0) * 100,
            2 => frac_s.parse::<u64>().unwrap_or(0) * 10,
            _ => frac_s[..3].parse::<u64>().unwrap_or(0),
        };
        min * 60_000 + sec * 1000 + frac
    }

    fn format_tag(ms: u64, open: char, close: char) -> String {
        let min = ms / 60_000;
        let sec = (ms % 60_000) / 1000;
        let cs = (ms % 1000) / 10;
        format!("{open}{min:02}:{sec:02}.{cs:02}{close}")
    }
}

#[derive(Clone)]
pub struct LyricsRepository {
    http: Client,
    overrides_file: PathBuf,
    overrides: Arc<RwLock<HashMap<String, LyricsDocument>>>,
    memory_cache: Arc<RwLock<HashMap<String, LyricsDocument>>>,
}

impl LyricsRepository {
    pub fn xdg_default() -> Self {
        let dir = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cadence-music");
        Self::at_file(dir.join("lyrics_overrides.json"))
    }

    pub fn at_file(path: impl AsRef<Path>) -> Self {
        let overrides_file = path.as_ref().to_path_buf();
        let initial: HashMap<String, LyricsDocument> = fs::read_to_string(&overrides_file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let http = Client::builder()
            .user_agent("CadenceMusic/1.0 (GNOME)")
            .timeout(std::time::Duration::from_secs(8))
            .build()
            .expect("lyrics http client");
        Self {
            http,
            overrides_file,
            overrides: Arc::new(RwLock::new(initial)),
            memory_cache: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    fn track_key(track: &Track) -> String {
        track.yt_video_id.clone().unwrap_or_else(|| {
            format!(
                "{}::{}",
                track.artist.trim().to_lowercase(),
                track.title.trim().to_lowercase()
            )
        })
    }

    pub fn save_override(&self, track: &Track, mut doc: LyricsDocument) {
        if !doc.source.ends_with("(Edited)") && doc.source != "Edited" {
            doc.source = format!("{} (Edited)", doc.source);
        }
        let key = Self::track_key(track);
        if let Ok(mut cache) = self.memory_cache.write() {
            cache.insert(key.clone(), doc.clone());
        }
        if let Ok(mut ov) = self.overrides.write() {
            ov.insert(key, doc);
            if let Some(parent) = self.overrides_file.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(body) = serde_json::to_string_pretty(&*ov) {
                let _ = fs::write(&self.overrides_file, body);
            }
        }
    }

    pub async fn resolve_lyrics(&self, track: &Track, innertube: &InnerTubeClient) -> Option<LyricsDocument> {
        let key = Self::track_key(track);
        if let Some(ov) = self.overrides.read().ok().and_then(|m| m.get(&key).cloned()) {
            return Some(ov);
        }
        if let Some(hit) = self.memory_cache.read().ok().and_then(|m| m.get(&key).cloned()) {
            return Some(hit);
        }
        if let Some(local) = Self::find_local_lrc(track) {
            self.cache_insert(&key, &local);
            return Some(local);
        }
        if let Some(ne) = self.fetch_netease(track).await {
            self.cache_insert(&key, &ne);
            return Some(ne);
        }
        if let Some(lrc) = self.fetch_lrclib(track).await {
            self.cache_insert(&key, &lrc);
            return Some(lrc);
        }
        if let Some(vid) = &track.yt_video_id {
            if let Ok(Some(plain)) = innertube.plain_lyrics(vid).await {
                if let Some(doc) = LrcParser::parse(&plain, "YT Music", track.duration_ms) {
                    self.cache_insert(&key, &doc);
                    return Some(doc);
                }
            }
        }
        None
    }

    fn cache_insert(&self, key: &str, doc: &LyricsDocument) {
        if let Ok(mut cache) = self.memory_cache.write() {
            if cache.len() > 128 {
                cache.clear();
            }
            cache.insert(key.to_string(), doc.clone());
        }
    }

    fn find_local_lrc(track: &Track) -> Option<LyricsDocument> {
        let music = dirs::audio_dir()?;
        let dirs_list = [
            music.clone(),
            music.join("Lyrics"),
            music.join("Cadence"),
        ];
        let title = sanitize_filename(&track.title);
        let artist = sanitize_filename(&track.artist);
        let names = [
            format!("{artist} - {title}.lrc"),
            format!("{title} - {artist}.lrc"),
            format!("{title}.lrc"),
        ];
        for d in dirs_list {
            for n in &names {
                let p = d.join(n);
                if let Ok(raw) = fs::read_to_string(&p) {
                    if let Some(doc) = LrcParser::parse(&raw, "Local LRC", track.duration_ms) {
                        return Some(doc);
                    }
                }
            }
        }
        None
    }

    async fn fetch_netease(&self, track: &Track) -> Option<LyricsDocument> {
        let q = format!("{} {}", track.title, track.artist);
        let search_url = format!(
            "https://music.163.com/api/search/get/web?s={}&type=1&limit=3",
            urlencoding::encode(&q)
        );
        let res: Value = self
            .http
            .get(&search_url)
            .header("Referer", "https://music.163.com/")
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        let song_id = res
            .get("result")?
            .get("songs")?
            .as_array()?
            .first()?
            .get("id")?
            .as_i64()?;
        let lrc_url = format!("https://music.163.com/api/song/lyric?id={song_id}&lv=1&kv=1&tv=-1&yv=1");
        let lrc: Value = self
            .http
            .get(&lrc_url)
            .header("Referer", "https://music.163.com/")
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        if let Some(yrc) = lrc.get("yrc").and_then(|y| y.get("lyric")).and_then(Value::as_str) {
            if let Some(doc) = LrcParser::parse_netease_yrc(yrc) {
                return Some(doc);
            }
        }
        let raw = lrc.get("lrc")?.get("lyric")?.as_str()?;
        LrcParser::parse(raw, "NetEase", track.duration_ms)
    }

    async fn fetch_lrclib(&self, track: &Track) -> Option<LyricsDocument> {
        let clean = AppleMusicMatcher::clean_title(&track.title);
        let artist = track.artist.split([',', '&']).next().unwrap_or(&track.artist).trim();
        let q = format!("{clean} {artist}");
        let url = format!("https://lrclib.net/api/search?q={}", urlencoding::encode(&q));
        let arr: Vec<Value> = self.http.get(&url).send().await.ok()?.json().await.ok()?;
        let target_sec = (track.duration_ms / 1000) as i64;
        let mut best: Option<(i64, String)> = None;
        for item in arr {
            let Some(synced) = item.get("syncedLyrics").and_then(Value::as_str) else {
                continue;
            };
            if synced.trim().is_empty() {
                continue;
            }
            let dur = item.get("duration").and_then(Value::as_f64).unwrap_or(0.0) as i64;
            let diff = if target_sec > 0 && dur > 0 {
                (target_sec - dur).abs()
            } else {
                0
            };
            if best.as_ref().map(|(bd, _)| diff < *bd).unwrap_or(true) {
                best = Some((diff, synced.to_string()));
            }
        }
        let (_, lrc) = best?;
        LrcParser::parse(&lrc, "LRCLIB", track.duration_ms)
    }

    pub fn export_lrc_to_music_folder(track: &Track, doc: &LyricsDocument) -> std::io::Result<PathBuf> {
        let dir = dirs::audio_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Cadence");
        fs::create_dir_all(&dir)?;
        let path = dir.join(format!(
            "{} - {}.lrc",
            sanitize_filename(&track.artist),
            sanitize_filename(&track.title)
        ));
        fs::write(&path, LrcParser::export_lrc(doc, &track.title, &track.artist))?;
        Ok(path)
    }
}

fn sanitize_filename(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_enhanced_word_synced_lrc_and_exports() {
        let raw = "[offset:150]\n[00:12.50]<00:12.50>Hello <00:13.10>world\n[00:15.00]Second line";
        let doc = LrcParser::parse(raw, "Test", 180_000).unwrap();
        assert_eq!(doc.offset_ms, 150);
        assert!(doc.is_word_synced);
        assert_eq!(doc.lines.len(), 2);
        assert_eq!(doc.lines[0].words.len(), 2);
        assert_eq!(doc.active_line_index(12_800), Some(0));
        let exported = LrcParser::export_lrc(&doc, "Song", "Artist");
        assert!(exported.contains("[offset:150]"));
        assert!(exported.contains("<00:12.50>Hello "));
    }
}
