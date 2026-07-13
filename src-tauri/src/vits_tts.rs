// 本地 VITS（sherpa-onnx-vits-zh-ll）离线合成
// 绕过 sherpa-rs VitsTts::new 的 rule_fsts 悬空指针 bug（.map(|v| v.as_ptr()) 立刻 drop）

use anyhow::{bail, Context, Result};
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use sherpa_rs_sys::{
    SherpaOnnxCreateOfflineTts, SherpaOnnxDestroyOfflineTts,
    SherpaOnnxDestroyOfflineTtsGeneratedAudio, SherpaOnnxOfflineTts,
    SherpaOnnxOfflineTtsConfig, SherpaOnnxOfflineTtsGenerate,
    SherpaOnnxOfflineTtsModelConfig, SherpaOnnxOfflineTtsVitsModelConfig,
};

/// 合成结果：单声道 f32 PCM
pub struct PcmAudio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

struct Engine {
    tts: *const SherpaOnnxOfflineTts,
}

// sherpa Offline TTS 可跨线程用；指针由我们独占管理
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

impl Drop for Engine {
    fn drop(&mut self) {
        if !self.tts.is_null() {
            unsafe { SherpaOnnxDestroyOfflineTts(self.tts) };
            self.tts = ptr::null();
        }
    }
}

static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
/// 打包后由 Tauri Resource 注入；开发态可为空
static BUNDLED_MODEL_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

fn cstr(s: &str) -> Result<CString> {
    CString::new(s).context("路径含内部 NUL")
}

/// 启动时设置打包进 App 的模型目录
pub fn set_bundled_model_dir(dir: PathBuf) {
    eprintln!("[vits] 绑定模型目录 {}", dir.display());
    if let Ok(mut guard) = BUNDLED_MODEL_DIR.lock() {
        *guard = Some(dir);
    }
}

fn push_if_unique(out: &mut Vec<PathBuf>, path: PathBuf) {
    if !out.iter().any(|p| p == &path) {
        out.push(path);
    }
}

/// 模型根目录：优先打包资源，其次开发态仓库路径
fn model_dir() -> Result<PathBuf> {
    let mut candidates = Vec::new();

    if let Ok(guard) = BUNDLED_MODEL_DIR.lock() {
        if let Some(dir) = guard.as_ref() {
            push_if_unique(&mut candidates, dir.clone());
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            // macOS .app：Contents/MacOS → Contents/Resources
            push_if_unique(
                &mut candidates,
                exe_dir.join("../Resources/models/sherpa-onnx-vits-zh-ll"),
            );
            push_if_unique(
                &mut candidates,
                exe_dir.join("resources/models/sherpa-onnx-vits-zh-ll"),
            );
            push_if_unique(
                &mut candidates,
                exe_dir.join("models/sherpa-onnx-vits-zh-ll"),
            );
        }
    }

    push_if_unique(
        &mut candidates,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../models/sherpa-onnx-vits-zh-ll"),
    );
    push_if_unique(&mut candidates, PathBuf::from("models/sherpa-onnx-vits-zh-ll"));
    push_if_unique(&mut candidates, PathBuf::from("../models/sherpa-onnx-vits-zh-ll"));

    for p in &candidates {
        if p.join("model.onnx").is_file() {
            return p
                .canonicalize()
                .with_context(|| format!("无法解析模型目录：{}", p.display()));
        }
    }
    bail!(
        "未找到语音模型。请先运行 tools/download_vits.sh，或确认安装包内已包含模型"
    )
}

fn require_file(dir: &Path, name: &str) -> Result<String> {
    let p = dir.join(name);
    if !p.is_file() {
        bail!("模型文件缺失：{}", p.display());
    }
    Ok(p.to_string_lossy().into_owned())
}

fn build_engine(dir: &Path) -> Result<Engine> {
    let model = require_file(dir, "model.onnx")?;
    let tokens = require_file(dir, "tokens.txt")?;
    let lexicon = require_file(dir, "lexicon.txt")?;
    let dict_dir = {
        let p = dir.join("dict");
        if !p.is_dir() {
            bail!("模型 dict 目录缺失：{}", p.display());
        }
        p.to_string_lossy().into_owned()
    };
    let rule_fsts = ["phone.fst", "date.fst", "number.fst"]
        .iter()
        .map(|n| require_file(dir, n))
        .collect::<Result<Vec<_>>>()?
        .join(",");

    eprintln!("[vits] 加载模型 {}", dir.display());

    // 全部 CString 必须活到 CreateOfflineTts 返回
    let model_c = cstr(&model)?;
    let tokens_c = cstr(&tokens)?;
    let lexicon_c = cstr(&lexicon)?;
    let dict_c = cstr(&dict_dir)?;
    let data_c = cstr("")?; // zh-ll 用 jieba+lexicon，不用 espeak
    let provider_c = cstr("cpu")?;
    let rule_fsts_c = cstr(&rule_fsts)?;
    let rule_fars_c = cstr("")?;

    let tts = unsafe {
        let model_config = SherpaOnnxOfflineTtsModelConfig {
            num_threads: 2,
            debug: 0,
            provider: provider_c.as_ptr(),
            vits: SherpaOnnxOfflineTtsVitsModelConfig {
                model: model_c.as_ptr(),
                lexicon: lexicon_c.as_ptr(),
                tokens: tokens_c.as_ptr(),
                data_dir: data_c.as_ptr(),
                noise_scale: 0.667,
                noise_scale_w: 0.65,
                length_scale: 1.0,
                dict_dir: dict_c.as_ptr(),
            },
            matcha: std::mem::zeroed(),
            kokoro: std::mem::zeroed(),
            kitten: std::mem::zeroed(),
        };
        let config = SherpaOnnxOfflineTtsConfig {
            model: model_config,
            rule_fsts: rule_fsts_c.as_ptr(),
            max_num_sentences: 2,
            rule_fars: rule_fars_c.as_ptr(),
            silence_scale: 0.4,
        };
        SherpaOnnxCreateOfflineTts(&config)
    };

    // Create 返回后配置字符串不再需要；tts 对象已拷贝内部状态
    drop((
        model_c, tokens_c, lexicon_c, dict_c, data_c, provider_c, rule_fsts_c, rule_fars_c,
    ));

    if tts.is_null() {
        bail!("创建 VITS 引擎失败（检查模型路径与 FST）");
    }
    eprintln!("[vits] 引擎就绪");
    Ok(Engine { tts })
}

fn with_engine<F, T>(f: F) -> Result<T>
where
    F: FnOnce(&Engine) -> Result<T>,
{
    let mut guard = ENGINE
        .lock()
        .map_err(|_| anyhow::anyhow!("VITS 引擎锁损坏"))?;
    if guard.is_none() {
        let dir = model_dir()?;
        *guard = Some(build_engine(&dir)?);
    }
    f(guard.as_ref().expect("引擎刚初始化"))
}

/// 峰值归一化到目标电平，解决 VITS 输出整体偏弱
const PCM_PEAK_TARGET: f32 = 0.95;

fn amplify(samples: &mut [f32]) {
    let peak = samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
    if peak < 1e-6 {
        return;
    }
    let gain = PCM_PEAK_TARGET / peak;
    for s in samples {
        *s = (*s * gain).clamp(-1.0, 1.0);
    }
}

fn generate(tts: *const SherpaOnnxOfflineTts, text: &str, sid: i32, speed: f32) -> Result<PcmAudio> {
    let text_c = cstr(text)?;
    unsafe {
        let audio_ptr = SherpaOnnxOfflineTtsGenerate(tts, text_c.as_ptr(), sid, speed);
        if audio_ptr.is_null() {
            bail!("VITS 合成失败：返回空音频");
        }
        let audio = &*audio_ptr;
        if audio.n <= 0 || audio.samples.is_null() {
            SherpaOnnxDestroyOfflineTtsGeneratedAudio(audio_ptr);
            bail!("VITS 未产出音频");
        }
        let mut samples =
            std::slice::from_raw_parts(audio.samples, audio.n as usize).to_vec();
        let sample_rate = audio.sample_rate as u32;
        SherpaOnnxDestroyOfflineTtsGeneratedAudio(audio_ptr);
        amplify(&mut samples);
        Ok(PcmAudio {
            samples,
            sample_rate,
        })
    }
}

/// 单句合成上限（字，含标点）；超长无句号则硬切
pub const MAX_CHUNK_CHARS: usize = 200;

fn is_sentence_end(ch: char) -> bool {
    matches!(ch, '。' | '！' | '？' | '；' | '!' | '?' | '\n')
}

fn is_soft_break(ch: char) -> bool {
    matches!(ch, '，' | '、' | ',' | '；' | '：' | ':' | ' ')
}

/// 按句号断句；无标点超过 [`MAX_CHUNK_CHARS`] 时优先在逗号处硬切
pub fn split_sentences(text: &str) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut cur = String::new();

    for ch in text.chars() {
        cur.push(ch);
        if is_sentence_end(ch) {
            push_trimmed(&mut out, &cur);
            cur.clear();
        } else if cur.chars().count() >= MAX_CHUNK_CHARS {
            hard_cut(&mut out, &mut cur);
        }
    }
    if !cur.trim().is_empty() {
        while cur.chars().count() > MAX_CHUNK_CHARS {
            hard_cut(&mut out, &mut cur);
        }
        push_trimmed(&mut out, &cur);
    }
    out
}

fn push_trimmed(out: &mut Vec<String>, s: &str) {
    let t = s.trim();
    if !t.is_empty() {
        out.push(t.to_string());
    }
}

/// 在上限处切开，优先回退到最近软断点；余下留在 cur
fn hard_cut(out: &mut Vec<String>, cur: &mut String) {
    let chars: Vec<char> = cur.chars().collect();
    if chars.len() < MAX_CHUNK_CHARS {
        return;
    }
    let window = &chars[..MAX_CHUNK_CHARS];
    let cut = window
        .iter()
        .enumerate()
        .rev()
        .find(|(_, c)| is_soft_break(**c))
        .map(|(i, _)| i + 1)
        .unwrap_or(MAX_CHUNK_CHARS);
    // 避免软断点在开头导致空切死循环
    let cut = if cut == 0 { MAX_CHUNK_CHARS } else { cut };
    let piece: String = chars[..cut].iter().collect();
    let rest: String = chars[cut..].iter().collect();
    push_trimmed(out, &piece);
    *cur = rest;
}

/// speaker_id：仅 2 / 4；speed：语速倍率（1.0 正常）
pub fn synthesize(text: &str, speaker_id: i32, speed: f32) -> Result<PcmAudio> {
    let text = text.trim();
    if text.is_empty() {
        bail!("文本为空");
    }
    if !matches!(speaker_id, 2 | 4) {
        bail!("音色 id 非法：{speaker_id}（应为 2/4）");
    }
    let speed = if speed <= 0.0 { 1.0 } else { speed };

    with_engine(|eng| {
        let audio = generate(eng.tts, text, speaker_id, speed)?;
        eprintln!(
            "[vits] 合成完成 samples={} rate={} sid={} peak_target={}",
            audio.samples.len(),
            audio.sample_rate,
            speaker_id,
            PCM_PEAK_TARGET
        );
        Ok(audio)
    })
}

/// 断句后逐句合成；迭代器在拉取时合成，与播放形成流水线
pub fn synthesize_chunks<'a>(
    chunks: &'a [String],
    speaker_id: i32,
    speed: f32,
    stop_flag: &'a AtomicBool,
) -> impl Iterator<Item = Result<(Vec<f32>, u32)>> + 'a {
    let total = chunks.len();
    chunks
        .iter()
        .enumerate()
        .take_while(move |_| !stop_flag.load(Ordering::Relaxed))
        .map(move |(i, chunk)| {
            eprintln!(
                "[vits] 断句合成 {}/{} chars={}",
                i + 1,
                total,
                chunk.chars().count()
            );
            synthesize(chunk, speaker_id, speed).map(|pcm| (pcm.samples, pcm.sample_rate))
        })
}

/// 前端音色 key → speaker id；非法则女声(2)
pub fn speaker_id_for_voice(voice: &str) -> i32 {
    match voice {
        "2" | "4" => voice.parse().unwrap_or(2),
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_by_sentence_punct() {
        let parts = split_sentences("第一句。第二句！第三句？尾部");
        assert_eq!(parts, vec!["第一句。", "第二句！", "第三句？", "尾部"]);
    }

    #[test]
    fn split_hard_cut_at_200() {
        let s: String = (0..250).map(|_| '字').collect();
        let parts = split_sentences(&s);
        assert!(parts.len() >= 2);
        assert!(parts.iter().all(|p| p.chars().count() <= MAX_CHUNK_CHARS));
        assert_eq!(parts.iter().map(|p| p.chars().count()).sum::<usize>(), 250);
    }

    #[test]
    fn split_hard_cut_prefers_comma() {
        let left: String = (0..180).map(|_| '甲').collect();
        let right: String = (0..50).map(|_| '乙').collect();
        let text = format!("{left}，{right}");
        let parts = split_sentences(&text);
        assert_eq!(parts.len(), 2);
        assert!(parts[0].ends_with('，'));
        assert!(parts[0].chars().count() <= MAX_CHUNK_CHARS);
        assert!(parts[1].chars().count() <= MAX_CHUNK_CHARS);
    }

    #[test]
    #[ignore = "需本地 models/sherpa-onnx-vits-zh-ll"]
    fn synthesize_smoke() {
        let audio = synthesize("你好，今天是2024年1月1日。", 2, 1.0).expect("合成失败");
        assert!(!audio.samples.is_empty());
        assert!(audio.sample_rate > 0);
        eprintln!("ok samples={} rate={}", audio.samples.len(), audio.sample_rate);
    }
}
