// Mili-TTS：中文前端、多音字与单句 PCM 合成

use anyhow::{bail, Context, Result};
use chibi_tts::model::{Model, Options, Output};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ops::Range;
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
        .context("请选择有效的音色")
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

#[derive(Debug)]
enum SynthesisError {
    Capacity,
    Model(String),
}

impl From<String> for SynthesisError {
    fn from(message: String) -> Self {
        Self::Model(message)
    }
}

struct SynthesizedSegment {
    range: Range<usize>,
    audio: Output,
}

fn checked_durations(
    durations: Vec<usize>,
    max_frames: usize,
) -> std::result::Result<Vec<usize>, SynthesisError> {
    let frames = durations
        .iter()
        .try_fold(0usize, |sum, frames| sum.checked_add(*frames));
    match frames {
        Some(frames) if frames > 0 && frames <= max_frames => Ok(durations),
        Some(0) => Err(SynthesisError::Model("语音时长预测为空".into())),
        _ => Err(SynthesisError::Capacity),
    }
}

fn split_phoneme_range(
    range: &Range<usize>,
    boundaries: &[usize],
) -> Result<(Range<usize>, Range<usize>)> {
    let middle = range.start + range.len() / 2;
    let cut = boundaries
        .iter()
        .copied()
        .filter(|&boundary| boundary > range.start && boundary < range.end)
        .min_by_key(|boundary| boundary.abs_diff(middle))
        .context("单个音节超过语音模型容量，无法继续分句")?;
    Ok((range.start..cut, cut..range.end))
}

fn synthesize_segments(
    ids: &[usize],
    tones: &[usize],
    max_tokens: usize,
    boundaries: &[usize],
    mut synthesize: impl FnMut(&[usize], &[usize]) -> std::result::Result<Output, SynthesisError>,
) -> Result<Vec<SynthesizedSegment>> {
    if ids.len() < 2 || ids.len() != tones.len() {
        bail!("语音符号与声调不匹配");
    }
    let last = ids.len() - 1;
    let mut pending = std::iter::once(1..last).collect::<Vec<_>>();
    let mut segments = Vec::new();
    while let Some(range) = pending.pop() {
        let mut segment_ids = Vec::with_capacity(range.len() + 2);
        let mut segment_tones = Vec::with_capacity(range.len() + 2);
        segment_ids.push(ids[0]);
        segment_tones.push(tones[0]);
        segment_ids.extend_from_slice(&ids[range.clone()]);
        segment_tones.extend_from_slice(&tones[range.clone()]);
        segment_ids.push(ids[last]);
        segment_tones.push(tones[last]);
        let result = if segment_ids.len() > max_tokens {
            Err(SynthesisError::Capacity)
        } else {
            synthesize(&segment_ids, &segment_tones)
        };
        match result {
            Ok(audio) => segments.push(SynthesizedSegment { range, audio }),
            Err(SynthesisError::Capacity) => {
                let (left, right) = split_phoneme_range(&range, boundaries)?;
                eprintln!("[mili] 容量继续分句 音素={}", segment_ids.len());
                pending.extend([right, left]);
            }
            Err(SynthesisError::Model(message)) => bail!("语音模型合成失败：{message}"),
        }
    }
    Ok(segments)
}

fn synthesize_phonemes(
    model: &Model<'_>,
    ids: &[usize],
    tones: &[usize],
    options: &Options,
) -> Result<Vec<SynthesizedSegment>> {
    // 在规范化后的完整音节或停顿后切分，保留原声调与顺序，不重新处理原文
    let boundaries = ids
        .iter()
        .enumerate()
        .filter_map(|(index, &id)| {
            let is_vowel = model.config.vowels.get(id).copied().unwrap_or(false);
            let is_pause = model
                .config
                .phones
                .get(id)
                .is_some_and(|is_phone| !is_phone);
            (is_vowel || is_pause).then_some(index + 1)
        })
        .collect::<Vec<_>>();
    synthesize_segments(
        ids,
        tones,
        model.config.max_tokens,
        &boundaries,
        |ids, tones| {
            // 音素容量在编码器前检查，帧容量在时长预测后、声码器前检查
            model.synthesize::<SynthesisError>(ids, tones, options, None, None, |durations| {
                checked_durations(durations, model.config.max_frames)
            })
        },
    )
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
        let segments = synthesize_phonemes(&model, &ids, &tones, &options)?;
        let mut samples = Vec::new();
        for segment in segments {
            eprintln!(
                "[mili] 容量分句 音素={} 帧数={}",
                segment.range.len() + 2,
                segment.audio.durations.iter().sum::<usize>()
            );
            samples.extend(segment.audio.audio);
        }
        if samples.iter().any(|sample| !sample.is_finite()) {
            bail!("语音合成产生无效采样");
        }
        Ok(PcmAudio {
            samples,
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

    fn fake_audio(ids: &[usize]) -> Output {
        Output {
            audio: vec![0.1; ids.len()],
            durations: vec![1; ids.len()],
            f0: Vec::new(),
        }
    }

    #[test]
    fn phoneme_capacity_keeps_syllables_and_tones_in_order() {
        let ids = vec![0, 10, 11, 12, 13, 14, 15, 1];
        let tones = vec![0, 0, 1, 0, 2, 0, 3, 0];
        let mut emitted = Vec::new();
        let segments = synthesize_segments(&ids, &tones, 6, &[3, 5, 7], |part, pitch| {
            assert!(part.len() <= 6);
            assert_eq!(part.first(), Some(&0));
            assert_eq!(part.last(), Some(&1));
            assert_eq!(pitch.first(), Some(&0));
            assert_eq!(pitch.last(), Some(&0));
            emitted.extend(
                part[1..part.len() - 1]
                    .iter()
                    .copied()
                    .zip(pitch[1..pitch.len() - 1].iter().copied()),
            );
            Ok(fake_audio(part))
        })
        .unwrap();
        assert_eq!(
            emitted,
            ids[1..7]
                .iter()
                .copied()
                .zip(tones[1..7].iter().copied())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            segments
                .iter()
                .flat_map(|segment| segment.range.clone())
                .collect::<Vec<_>>(),
            (1..7).collect::<Vec<_>>()
        );
    }

    #[test]
    fn exact_token_capacity_does_not_split() {
        let ids = [0, 10, 11, 12, 13, 1];
        let segments =
            synthesize_segments(&ids, &[0; 6], 6, &[3, 5], |part, _| Ok(fake_audio(part))).unwrap();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].range, 1..5);
    }

    #[test]
    fn frame_capacity_splits_before_audio_generation() {
        let ids = [0, 10, 11, 12, 13, 1];
        let mut generated = 0;
        let segments = synthesize_segments(&ids, &[0; 6], 6, &[3, 5], |part, _| {
            checked_durations(vec![2; part.len()], 8)?;
            generated += 1;
            Ok(fake_audio(part))
        })
        .unwrap();
        assert_eq!(generated, 2);
        assert_eq!(
            segments
                .iter()
                .map(|segment| segment.range.clone())
                .collect::<Vec<_>>(),
            [1..3, 3..5]
        );
    }

    #[test]
    fn frame_boundary_and_overflow_are_checked() {
        assert_eq!(checked_durations(vec![4, 4], 8).unwrap(), vec![4, 4]);
        assert!(matches!(
            checked_durations(vec![4, 5], 8),
            Err(SynthesisError::Capacity)
        ));
        assert!(matches!(
            checked_durations(vec![usize::MAX, 1], 8),
            Err(SynthesisError::Capacity)
        ));
        assert!(matches!(
            checked_durations(vec![0, 0], 8),
            Err(SynthesisError::Model(_))
        ));
    }

    #[test]
    fn model_errors_do_not_trigger_splitting() {
        let mut attempts = 0;
        let result = synthesize_segments(&[0, 10, 11, 1], &[0; 4], 4, &[2, 3], |_, _| {
            attempts += 1;
            Err(SynthesisError::from("其他模型错误".to_owned()))
        });
        assert_eq!(attempts, 1);
        assert!(result.err().unwrap().to_string().contains("其他模型错误"));
    }

    #[test]
    fn indivisible_syllable_and_invalid_input_fail_explicitly() {
        let result = synthesize_segments(&[0, 10, 11, 1], &[0; 4], 3, &[3], |_, _| {
            panic!("超容量不得运行模型")
        });
        assert!(result.err().unwrap().to_string().contains("单个音节"));
        assert!(synthesize_segments(&[], &[], 4, &[], |_, _| unreachable!()).is_err());
        assert!(synthesize_segments(&[0, 1], &[0], 4, &[], |_, _| unreachable!()).is_err());
    }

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
    fn normalized_capacity_regressions() {
        for (text, speed) in [("㍿".repeat(60), 1.5), ("Ⅷ".repeat(60), 1.0)] {
            let chunks = split_sentences(&text);
            assert_eq!(chunks.concat(), text);
            for chunk in chunks {
                let pcm = synthesize(&chunk, "suqing", speed).expect("规范化容量边界应完整合成");
                assert_eq!(pcm.sample_rate, 24_000);
                assert!(!pcm.samples.is_empty());
                assert!(pcm.samples.iter().all(|sample| sample.is_finite()));
            }
        }
    }

    #[test]
    #[ignore = "需要 tools/download_mili.sh 下载的真实模型"]
    fn real_model_normalized_segments() {
        let engine = Engine::load().unwrap();
        let voice = voice("suqing").unwrap();
        let bytes = ModelBytes::load(&model_dir().join(voice.file)).unwrap();
        let gguf = chibi_core::gguf::read(bytes.as_bytes()).unwrap();
        let model = Model::new(&gguf).unwrap();
        for (text, speed) in [("㍿".repeat(60), 1.5), ("Ⅷ".repeat(60), 1.0)] {
            let output = engine.frontend.to_zh_l1_with_neural(&text, &engine.yomi);
            let ids = output
                .symbols
                .iter()
                .map(|symbol| usize::from(engine.frontend.symbol_id(symbol).unwrap()))
                .collect::<Vec<_>>();
            let tones = output
                .tones
                .iter()
                .map(|&tone| usize::from(tone))
                .collect::<Vec<_>>();
            let options = Options {
                voice: 0,
                speed,
                pitch_shift: 0.0,
                pitch_range: 1.0,
                seed: 42,
            };
            let mut predicted_frames = 0;
            let original =
                model.synthesize::<String>(&ids, &tones, &options, None, None, |durations| {
                    predicted_frames = durations.iter().sum();
                    Err("容量基线只预测时长，不运行声码器".into())
                });
            assert!(original.is_err());
            assert!(
                ids.len() > model.config.max_tokens || predicted_frames > model.config.max_frames,
                "回归输入必须在原链路超过实际模型容量"
            );
            let segments = synthesize_phonemes(&model, &ids, &tones, &options).unwrap();
            assert!(segments.len() > 1, "两个复现应触发容量分句");
            let emitted = segments
                .iter()
                .flat_map(|segment| segment.range.clone())
                .collect::<Vec<_>>();
            assert_eq!(emitted, (1..ids.len() - 1).collect::<Vec<_>>());
            for segment in &segments {
                assert!(segment.range.len() + 2 <= model.config.max_tokens);
                assert_eq!(segment.audio.durations.len(), segment.range.len() + 2);
                let frames = segment.audio.durations.iter().sum::<usize>();
                assert!(frames > 0 && frames <= model.config.max_frames);
                assert_eq!(segment.audio.audio.len(), frames * model.config.hop);
                assert!(segment.audio.audio.iter().all(|sample| sample.is_finite()));
            }
            eprintln!(
                "[mili] 容量回归 原音素={} 分段={} 语速={}",
                ids.len(),
                segments.len(),
                speed
            );
        }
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
