use crate::models::{AppThemeMode, CadencePreferences};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct PreferencesRepository {
    path: PathBuf,
}

impl PreferencesRepository {
    pub fn xdg_default() -> Self {
        let base = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cadence-music");
        Self {
            path: base.join("preferences.json"),
        }
    }

    pub fn at_path(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
        }
    }

    pub fn load(&self) -> CadencePreferences {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return CadencePreferences::default();
        };
        let mut prefs: CadencePreferences = serde_json::from_str(&raw).unwrap_or_default();
        prefs.now_playing_blur_strength = prefs.now_playing_blur_strength.clamp(0.015, 0.24);
        prefs.crossfade_seconds = prefs.crossfade_seconds.min(12);
        prefs.smart_cache_cap_gb = prefs.smart_cache_cap_gb.min(10);
        prefs
    }

    pub fn save(&self, prefs: &CadencePreferences) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut clamped = prefs.clone();
        clamped.now_playing_blur_strength = clamped.now_playing_blur_strength.clamp(0.015, 0.24);
        clamped.crossfade_seconds = clamped.crossfade_seconds.min(12);
        clamped.smart_cache_cap_gb = clamped.smart_cache_cap_gb.min(10);
        let tmp = self.path.with_extension("json.tmp");
        let serialized = serde_json::to_string_pretty(&clamped)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(&tmp, serialized)?;
        fs::rename(tmp, &self.path)?;
        Ok(())
    }

    pub fn update(&self, mutate: impl FnOnce(&mut CadencePreferences)) -> std::io::Result<CadencePreferences> {
        let mut current = self.load();
        mutate(&mut current);
        current.now_playing_blur_strength = current.now_playing_blur_strength.clamp(0.015, 0.24);
        current.crossfade_seconds = current.crossfade_seconds.min(12);
        current.smart_cache_cap_gb = current.smart_cache_cap_gb.min(10);
        self.save(&current)?;
        Ok(current)
    }

    pub fn set_theme_mode(&self, mode: AppThemeMode) -> std::io::Result<CadencePreferences> {
        self.update(|p| p.theme_mode = mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_clamps_preferences() {
        let dir = std::env::temp_dir().join(format!("cadence_prefs_test_{}", std::process::id()));
        let repo = PreferencesRepository::at_path(dir.join("prefs.json"));
        let saved = repo
            .update(|p| {
                p.crossfade_seconds = 99;
                p.smart_cache_cap_gb = 42;
                p.theme_mode = AppThemeMode::Amoled;
                p.yt_cookie = "SAPISID=abc".into();
            })
            .unwrap();
        assert_eq!(saved.crossfade_seconds, 12);
        assert_eq!(saved.smart_cache_cap_gb, 10);
        assert_eq!(saved.theme_mode, AppThemeMode::Amoled);
        let loaded = repo.load();
        assert_eq!(loaded, saved);
        let _ = fs::remove_dir_all(dir);
    }
}
