// 音频播放：rodio 0.22（DeviceSinkBuilder + Player）
// mp3 / 单声道 f32 PCM；spawn_blocking 中同步等待，stop_flag 控制停止
// 注意：MixerDeviceSink 必须活到播完，drop 会立刻静音

use anyhow::{bail, Result};
use rodio::buffer::SamplesBuffer;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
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
    // sink 持有到函数结束
    drop(sink);
    Ok(())
}

/// 按序拉取 PCM 并连续 append；拉下一段时上一段已在播（流水线）
/// `on_started`：首段入队后回调一次（用于切到「朗读中」）
pub fn play_pcm_stream_blocking<I, F>(
    chunks: I,
    stop_flag: Arc<AtomicBool>,
    mut on_started: F,
) -> Result<()>
where
    I: IntoIterator<Item = Result<(Vec<f32>, u32)>>,
    F: FnMut(),
{
    if stop_flag.load(Ordering::Relaxed) {
        return Ok(());
    }

    // sink 与 player 同寿；提前 drop sink 会导致无声
    let mut sink: Option<MixerDeviceSink> = None;
    let mut player: Option<Player> = None;
    let mut started = false;

    for item in chunks {
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        let (samples, sample_rate) = match item {
            Ok(v) => v,
            Err(e) => {
                if let Some(p) = player.as_ref() {
                    p.stop();
                }
                return Err(e);
            }
        };
        if samples.is_empty() {
            continue;
        }
        let channels = NonZeroU16::new(1).expect("声道数");
        let rate =
            NonZeroU32::new(sample_rate).ok_or_else(|| anyhow::anyhow!("采样率非法"))?;

        if player.is_none() {
            let s = DeviceSinkBuilder::open_default_sink()?;
            player = Some(Player::connect_new(s.mixer()));
            sink = Some(s);
        }
        let p = player.as_ref().expect("player 刚创建");
        p.append(SamplesBuffer::new(channels, rate, samples));
        if !started {
            started = true;
            on_started();
        }
    }

    match player.as_ref() {
        Some(p) => {
            wait_player(p, &stop_flag);
            drop(sink);
            Ok(())
        }
        None => bail!("PCM 为空"),
    }
}
