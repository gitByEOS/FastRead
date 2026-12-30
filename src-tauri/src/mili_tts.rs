// Mili-TTS：中文前端、多音字与单句 PCM 合成

use anyhow::{bail, Context, Result};
use chibi_tts::model::{Model, Options};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use zh_frontend::{MiliYomiZh, ZhFrontend};

pub const MODEL_DIRECTORY: &str = "models/mili-tts";
pub const MAX_CHUNK_CHARS: usize = 60;
const YOMI_FILE: &str = "mili-yomi-zh-q8_0.gguf";
const MODEL_HASHES: &str = include_str!("../../tools/mili-models.sha256");

#[derive(Clone, Copy, serde::Serialize)]
pub struct Voice {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    #[serde(skip)]
    file: &'static str,
}

pub const VOICES: [Voice; 3] = [
    Voice {
        key: "suqing",
        name: "苏晴",
        description: "温暖自然 · 女声",
        file: "mili-tts-zh-suqing-q8_0.gguf",
    },
    Voice {
        key: "linxi",
        name: "林溪",
        description: "清晰明快 · 女声",
        file: "mili-tts-zh-linxi-q8_0.gguf",
    },
    Voice {
        key: "luchuan",
        name: "陆川",
        description: "沉稳清晰 · 男声",
        file: "mili-tts-zh-luchuan-q8_0.gguf",
    },
];

pub fn voice(key: &str) -> Result<&'static Voice> {
    VOICES
        .iter()
        .find(|voice| voice.key == key)
        .context("请选择有效的离线音色")
}

pub struct PcmAudio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

struct ModelBytes {
    words: Vec<u32>,
    length: usize,
}

impl ModelBytes {
    fn load(path: &Path) -> Result<Self> {
        let bytes = verified_bytes(path)?;
        let mut words = vec![0; bytes.len().div_ceil(4)];
        for (word, chunk) in words.iter_mut().zip(bytes.chunks(4)) {
            let mut padded = [0; 4];
            padded[..chunk.len()].copy_from_slice(chunk);
            *word = u32::from_ne_bytes(padded);
        }
        Ok(Self {
            words,
            length: bytes.len(),
        })
    }

    fn as_bytes(&self) -> &[u8] {
        // u32 缓冲区保证 GGUF 的四字节对齐，字节切片不越界且不延长所有权
        unsafe { std::slice::from_raw_parts(self.words.as_ptr().cast(), self.length) }
    }
}

fn verified_bytes(path: &Path) -> Result<Vec<u8>> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("模型文件名无效")?;
    let expected_hash = MODEL_HASHES
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find(|(_, remote)| remote.rsplit('/').next() == Some(name))
        .map(|(hash, _)| hash)
        .context("模型未列入校验清单")?;
    let bytes = std::fs::read(path).with_context(|| {
        format!(
            "无法读取语音模型 {}，请运行 tools/download_mili.sh",
            path.display()
        )
    })?;
    let actual_hash = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if actual_hash != expected_hash {
        bail!(
            "语音模型校验失败：{}，请重新运行 tools/download_mili.sh",
            path.display()
        );
    }
    Ok(bytes)
}

struct Engine {
    frontend: ZhFrontend,
    yomi: MiliYomiZh,
    voices: HashMap<&'static str, ModelBytes>,
}

static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
static MODEL_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_model_dir(path: PathBuf) -> Result<()> {
    MODEL_DIR
        .set(path)
        .map_err(|_| anyhow::anyhow!("语音模型目录已初始化"))
}

fn model_dir() -> &'static Path {
    MODEL_DIR
        .get_or_init(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("项目目录")
                .join(MODEL_DIRECTORY)
        })
        .as_path()
}

impl Engine {
    fn load() -> Result<Self> {
        let bytes = verified_bytes(&model_dir().join(YOMI_FILE))?;
        let yomi = MiliYomiZh::from_bytes(&bytes).map_err(anyhow::Error::msg)?;
        eprintln!("[mili] 中文前端与多音字模型已加载");
        Ok(Self {
            frontend: ZhFrontend::new(),
            yomi,
            voices: HashMap::new(),
        })
    }

    fn synthesize(&mut self, text: &str, voice: &Voice, speed: f32) -> Result<PcmAudio> {
        if !self.voices.contains_key(voice.key) {
            let bytes = ModelBytes::load(&model_dir().join(voice.file))?;
            self.voices.insert(voice.key, bytes);
            eprintln!("[mili] 已加载音色 {}", voice.name);
        }
        let output = self.frontend.to_zh_l1_with_neural(text, &self.yomi);
        if output.symbols.is_empty() {
            return Ok(PcmAudio {
                samples: Vec::new(),
                sample_rate: 24_000,
            });
        }
        let ids = output
            .symbols
            .iter()
            .map(|symbol| {
                self.frontend
                    .symbol_id(symbol)
                    .map(usize::from)
                    .context("无法识别的语音符号")
            })
            .collect::<Result<Vec<_>>>()?;
        let tones = output
            .tones
            .iter()
            .map(|&tone| usize::from(tone))
            .collect::<Vec<_>>();
        let bytes = self.voices.get(voice.key).expect("音色已加载");
        let gguf = chibi_core::gguf::read(bytes.as_bytes()).map_err(anyhow::Error::msg)?;
        let model = Model::new(&gguf).map_err(anyhow::Error::msg)?;
        let options = Options {
            voice: 0,
            speed,
            pitch_shift: 0.0,
            pitch_range: 1.0,
            seed: 42,
        };
        let audio = model
            .synthesize::<String>(&ids, &tones, &options, None, None, Ok)
            .map_err(anyhow::Error::msg)?;
        if audio.audio.iter().any(|sample| !sample.is_finite()) {
            bail!("语音合成产生无效采样");
        }
        Ok(PcmAudio {
            samples: audio.audio,
            sample_rate: model.config.sample_rate as u32,
        })
    }
}

pub fn split_sentences(text: &str) -> Vec<String> {
    zh_frontend::splitter::split_sentences(text, MAX_CHUNK_CHARS)
}

pub fn synthesize(text: &str, voice_key: &str, speed: f32) -> Result<PcmAudio> {
    let voice = voice(voice_key)?;
    if !speed.is_finite() || !(1.0..=3.0).contains(&speed) {
        bail!("语速应在 1 到 3 倍之间");
    }
    let mut guard = ENGINE
        .lock()
        .map_err(|_| anyhow::anyhow!("语音引擎状态异常"))?;
    if guard.is_none() {
        *guard = Some(Engine::load()?);
    }
    guard
        .as_mut()
        .expect("引擎已加载")
        .synthesize(text, voice, speed)
}

pub fn synthesize_chunks<'a>(
    chunks: &'a [String],
    voice: &'a str,
    speed: f32,
    stop_flag: &'a AtomicBool,
) -> impl Iterator<Item = Result<(Vec<f32>, u32)>> + 'a {
    chunks
        .iter()
        .take_while(move |_| !stop_flag.load(Ordering::Relaxed))
        .map(move |chunk| {
            let started = std::time::Instant::now();
            let pcm = synthesize(chunk, voice, speed)?;
            eprintln!(
                "[mili] 合成完成 字数={} 采样={} 耗时={}ms",
                chunk.chars().count(),
                pcm.samples.len(),
                started.elapsed().as_millis()
            );
            Ok((pcm.samples, pcm.sample_rate))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_bounds_and_content() {
        for text in [
            "你好。世界！尾句".to_owned(),
            "字".repeat(250),
            format!("{}，{}", "甲".repeat(50), "乙".repeat(50)),
        ] {
            let chunks = split_sentences(&text);
            assert!(!chunks.is_empty());
            assert!(chunks
                .iter()
                .all(|chunk| chunk.chars().count() <= MAX_CHUNK_CHARS));
            assert_eq!(chunks.concat(), text);
        }
        assert!(split_sentences("  \n ").is_empty());
    }

    #[test]
    fn reject_invalid_settings_before_loading() {
        assert!(synthesize("你好", "missing", 1.0).is_err());
        for speed in [f32::NAN, f32::INFINITY, 0.0, 3.1] {
            assert!(synthesize("你好", "suqing", speed).is_err());
        }
    }

    #[test]
    fn cancelled_chunks_do_not_load_models() {
        let flag = AtomicBool::new(true);
        let chunks = vec!["你好".to_owned()];
        assert_eq!(synthesize_chunks(&chunks, "suqing", 1.0, &flag).count(), 0);
    }

    #[test]
    #[ignore = "需要 tools/download_mili.sh 下载的真实模型"]
    fn real_model_all_voices_and_speeds() {
        for voice in VOICES {
            for speed in [1.0, 2.0, 3.0] {
                let pcm = synthesize(
                    "今天是2026年12月30日，一行人去银行，支付了12.5元。",
                    voice.key,
                    speed,
                )
                .unwrap();
                assert_eq!(pcm.sample_rate, 24_000);
                assert!(!pcm.samples.is_empty());
                assert!(pcm
                    .samples
                    .iter()
                    .all(|sample| sample.is_finite() && sample.abs() <= 1.0));
                eprintln!(
                    "[mili] 实测 音色={} 语速={} 音频秒数={:.2}",
                    voice.key,
                    speed,
                    pcm.samples.len() as f32 / pcm.sample_rate as f32
                );
            }
        }
    }
}
