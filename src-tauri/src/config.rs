// 配置持久化：引擎/声音/语速/快捷键，存到用户配置目录 JSON

use anyhow::Result;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

const CONFIG_FILE: &str = "config.json";
const DEFAULT_HOTKEY: &str = "Control+R";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// "vits-zh" | "edge"
    #[serde(default = "default_engine")]
    pub engine: String,
    pub voice: String,
    pub rate: f32,
    pub hotkey: String,
}

fn default_engine() -> String {
    "vits-zh".into()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            engine: default_engine(),
            voice: "2".into(),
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
        {
            let mut guard = self.inner.lock().unwrap();
            *guard = config.clone();
        }
        write_config(&self.path, &config)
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

fn read_config() -> (std::path::PathBuf, Config) {
    let path = config_path();
    let cfg = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Config>(&s).ok())
        .unwrap_or_default();
    (path, cfg)
}

fn write_config(path: &std::path::Path, cfg: &Config) -> Result<()> {
    let s = serde_json::to_string_pretty(cfg)?;
    std::fs::write(path, s)?;
    Ok(())
}
