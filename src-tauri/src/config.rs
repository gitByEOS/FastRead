// 配置持久化：声音、语速与快捷键，存到用户配置目录 JSON

use anyhow::Result;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

const CONFIG_FILE: &str = "config.json";
pub const DEFAULT_HOTKEY: &str = "Control+Backquote";
const DEFAULT_RATE: f32 = 1.5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub voice: String,
    pub rate: f32,
    pub hotkey: String,
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        crate::mili_tts::voice(&self.voice)?;
        if !self.rate.is_finite() || !(1.0..=3.0).contains(&self.rate) {
            anyhow::bail!("语速应在 1 到 3 倍之间");
        }
        Ok(())
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            voice: "suqing".into(),
            rate: DEFAULT_RATE,
            hotkey: DEFAULT_HOTKEY.into(),
        }
    }
}

pub struct ConfigState {
    inner: Mutex<Config>,
    path: std::path::PathBuf,
}

impl ConfigState {
    pub fn load() -> Result<Self> {
        let (path, cfg) = read_config();
        Ok(Self {
            inner: Mutex::new(cfg),
            path,
        })
    }

    pub fn get(&self) -> Config {
        self.inner.lock().unwrap().clone()
    }

    pub fn set(&self, config: Config) -> Result<()> {
        config.validate()?;
        let mut guard = self.inner.lock().unwrap();
        write_config(&self.path, &config)?;
        *guard = config;
        Ok(())
    }

    pub fn hotkey(&self) -> String {
        self.inner.lock().unwrap().hotkey.clone()
    }
}

fn config_path() -> std::path::PathBuf {
    let proj = ProjectDirs::from("com", "bole", "edge-tts").expect("无法获取配置目录");
    let dir = proj.config_dir().to_path_buf();
    let _ = std::fs::create_dir_all(&dir);
    dir.join(CONFIG_FILE)
}

fn normalize_voice_settings(mut config: Config) -> Config {
    if crate::mili_tts::voice(&config.voice).is_err() {
        eprintln!("[config] 无效音色，重置为苏晴");
        config.voice = "suqing".into();
    }
    if !config.rate.is_finite() || !(1.0..=3.0).contains(&config.rate) {
        config.rate = DEFAULT_RATE;
    }
    config
}

fn read_config() -> (std::path::PathBuf, Config) {
    let path = config_path();
    let cfg = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Config>(&s).ok())
        .map(normalize_voice_settings)
        .unwrap_or_default();
    (path, cfg)
}

fn write_config(path: &std::path::Path, cfg: &Config) -> Result<()> {
    let s = serde_json::to_string_pretty(cfg)?;
    std::fs::write(path, s)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_use_one_point_five_and_control_backquote() {
        let config = Config::default();
        assert_eq!(config.rate, 1.5);
        let shortcut: tauri_plugin_global_shortcut::Shortcut = config.hotkey.parse().unwrap();
        assert_eq!(shortcut.key, tauri_plugin_global_shortcut::Code::Backquote);
        assert_eq!(
            shortcut.mods,
            tauri_plugin_global_shortcut::Modifiers::CONTROL
        );
    }

    #[test]
    fn valid_saved_settings_are_preserved() {
        let config = Config {
            rate: 1.0,
            hotkey: "Control+R".into(),
            ..Config::default()
        };
        let normalized = normalize_voice_settings(config);
        assert_eq!(normalized.rate, 1.0);
        assert_eq!(normalized.hotkey, "Control+R");
    }

    #[test]
    fn only_mili_voices_are_accepted() {
        for voice in crate::mili_tts::VOICES {
            let config = Config {
                voice: voice.key.into(),
                ..Config::default()
            };
            assert!(config.validate().is_ok());
        }
        for voice in ["xiaoxiao", "xiaoyi", "4", "unknown"] {
            let config = Config {
                voice: voice.into(),
                ..Config::default()
            };
            assert!(config.validate().is_err());
        }
    }

    #[test]
    fn old_online_config_uses_local_voice_and_preserves_preferences() {
        let config: Config = serde_json::from_str(
            r#"{"engine":"edge","voice":"xiaoyi","rate":1.75,"hotkey":"Alt+R"}"#,
        )
        .unwrap();
        let config = normalize_voice_settings(config);
        assert_eq!(config.voice, "suqing");
        assert_eq!(config.rate, 1.75);
        assert_eq!(config.hotkey, "Alt+R");
        assert!(serde_json::to_value(config)
            .unwrap()
            .get("engine")
            .is_none());
    }

    #[test]
    fn failed_persistence_does_not_change_live_config() {
        let state = ConfigState {
            inner: Mutex::new(Config::default()),
            path: std::env::temp_dir()
                .join(format!("fastread-missing-{}", uuid::Uuid::new_v4()))
                .join("config.json"),
        };
        let config = Config {
            voice: "linxi".into(),
            ..Config::default()
        };
        assert!(state.set(config).is_err());
        assert_eq!(state.get().voice, "suqing");
    }
}
