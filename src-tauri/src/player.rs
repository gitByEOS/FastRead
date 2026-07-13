// 音频播放：rodio 0.22（DeviceSinkBuilder + Player）
// mp3 / 单声道 f32 PCM；spawn_blocking 中同步等待，stop_flag 控制停止

use anyhow::{bail, Result};
use rodio::buffer::SamplesBuffer;
use rodio::{Decoder, DeviceSinkBuilder, Player};
use std::io::Cursor;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn wait_player(player: &Player, stop_flag: &AtomicBool) {
    while !player.empty() && !stop_flag.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
    }
    if stop_flag.load(Ordering::Relaxed) {
        player.stop();
    } else {
        // 让 device buffer 尾部播完，避免截断
        std::thread::sleep(Duration::from_millis(180));
    }
}

/// 同步播放 mp3 字节流直到结束或 stop_flag 置位
pub fn play_blocking(mp3: Vec<u8>, stop_flag: Arc<AtomicBool>) -> Result<()> {
    if stop_flag.load(Ordering::Relaxed) {
        return Ok(());
    }

    let decoder = Decoder::new_mp3(Cursor::new(mp3))?;
    let sink = DeviceSinkBuilder::open_default_sink()?;
    let player = Player::connect_new(sink.mixer());
    player.append(decoder);
    wait_player(&player, &stop_flag);
    Ok(())
}

/// 同步播放单声道 f32 PCM（VITS 输出）
pub fn play_pcm_blocking(
    samples: Vec<f32>,
    sample_rate: u32,
    stop_flag: Arc<AtomicBool>,
) -> Result<()> {
    if stop_flag.load(Ordering::Relaxed) {
        return Ok(());
    }
    let channels = NonZeroU16::new(1).expect("声道数");
    let rate = NonZeroU32::new(sample_rate).ok_or_else(|| anyhow::anyhow!("采样率非法"))?;
    if samples.is_empty() {
        bail!("PCM 为空");
    }

    let source = SamplesBuffer::new(channels, rate, samples);
    let sink = DeviceSinkBuilder::open_default_sink()?;
    let player = Player::connect_new(sink.mixer());
    player.append(source);
    wait_player(&player, &stop_flag);
    Ok(())
}
