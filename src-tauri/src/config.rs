// 配置持久化：引擎/声音/语速/快捷键，存到用户配置目录 JSON

use anyhow::Result;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

const CONFIG_FILE: &str = "config.json";
const DEFAULT_HOTKEY: &str = "Control+R";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// "mili-zh" | "edge"
    #[serde(default = "default_engine")]
    pub engine: String,
    pub voice: String,
    pub rate: f32,
    pub hotkey: String,
}

fn default_engine() -> String {
    "mili-zh".into()
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        match self.engine.as_str() {
            "mili-zh" => {
                crate::mili_tts::voice(&self.voice)?;
            }
            "edge" if matches!(self.voice.as_str(), "xiaoxiao" | "xiaoyi") => {}
            _ => anyhow::bail!("请选择有效的语音引擎与音色"),
        }
        if !self.rate.is_finite() || !(1.0..=3.0).contains(&self.rate) {
            anyhow::bail!("语速应在 1 到 3 倍之间");
        }
        Ok(())
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            engine: default_engine(),
            voice: "suqing".into(),
            rate: 1.0,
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
    if config.validate().is_err() {
        eprintln!("[config] 已移除或无效的语音设置，重置为 Mili 默认音色");
        config.engine = default_engine();
        config.voice = "suqing".into();
        config.rate = 1.0;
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
    fn voice_and_engine_must_match() {
        assert!(Config::default().validate().is_ok());
        for (engine, voice) in [
            ("mili-zh", "xiaoxiao"),
            ("edge", "suqing"),
            ("unknown", "suqing"),
        ] {
            let config = Config {
                engine: engine.into(),
                voice: voice.into(),
                ..Config::default()
            };
            assert!(config.validate().is_err());
        }
    }

    #[test]
    fn removed_voice_settings_preserve_shortcut() {
        let config = Config {
            engine: "vits-zh".into(),
            voice: "4".into(),
            hotkey: "Alt+R".into(),
            ..Config::default()
        };
        let normalized = normalize_voice_settings(config);
        assert_eq!(normalized.engine, "mili-zh");
        assert_eq!(normalized.voice, "suqing");
        assert_eq!(normalized.hotkey, "Alt+R");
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
