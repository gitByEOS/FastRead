// 音频播放：合成队列与设备播放分离，停止不等待当前句合成

use anyhow::{bail, Result};
use rodio::buffer::SamplesBuffer;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use std::io::Cursor;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const POLL_INTERVAL: Duration = Duration::from_millis(20);

fn wait_player(player: &Player, stop_flag: &AtomicBool) {
    while !player.empty() && !stop_flag.load(Ordering::Relaxed) {
        std::thread::sleep(POLL_INTERVAL);
    }
    if stop_flag.load(Ordering::Relaxed) {
        player.stop();
    } else {
        std::thread::sleep(Duration::from_millis(180));
    }
}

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

pub fn play_pcm_stream_blocking<I, F>(
    chunks: I,
    stop_flag: Arc<AtomicBool>,
    on_started: F,
) -> Result<()>
where
    I: IntoIterator<Item = Result<(Vec<f32>, u32)>> + Send,
    F: FnMut(),
{
    std::thread::scope(|scope| {
        let (sender, receiver) = mpsc::sync_channel(1);
        let producer_flag = stop_flag.clone();
        scope.spawn(move || {
            for chunk in chunks {
                if producer_flag.load(Ordering::Relaxed) || sender.send(chunk).is_err() {
                    break;
                }
            }
        });
        consume_pcm(receiver, &stop_flag, on_started)
    })
}

fn consume_pcm<F: FnMut()>(
    receiver: mpsc::Receiver<Result<(Vec<f32>, u32)>>,
    stop_flag: &AtomicBool,
    mut on_started: F,
) -> Result<()> {
    let mut sink: Option<MixerDeviceSink> = None;
    let mut player: Option<Player> = None;
    while !stop_flag.load(Ordering::Relaxed) {
        let item = match receiver.recv_timeout(POLL_INTERVAL) {
            Ok(item) => item,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let (samples, sample_rate) = item?;
        if samples.is_empty() {
            continue;
        }
        let rate = NonZeroU32::new(sample_rate).ok_or_else(|| anyhow::anyhow!("采样率非法"))?;
        if player.is_none() {
            let device = DeviceSinkBuilder::open_default_sink()?;
            player = Some(Player::connect_new(device.mixer()));
            sink = Some(device);
            on_started();
        }
        let output = player.as_ref().expect("播放器已初始化");
        while output.len() >= 2 && !stop_flag.load(Ordering::Relaxed) {
            std::thread::sleep(POLL_INTERVAL);
        }
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        output.append(SamplesBuffer::new(
            NonZeroU16::new(1).expect("单声道"),
            rate,
            samples,
        ));
    }
    if let Some(player) = player.as_ref() {
        wait_player(player, stop_flag);
    } else if !stop_flag.load(Ordering::Relaxed) {
        bail!("未找到可朗读的文字");
    }
    drop(sink);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_does_not_require_audio_device() {
        let flag = Arc::new(AtomicBool::new(true));
        let chunks = vec![Ok((vec![0.1], 24_000))];
        play_pcm_stream_blocking(chunks, flag, || panic!("已停止时不应播放")).unwrap();
    }

    #[test]
    fn empty_audio_reports_no_readable_text() {
        let flag = Arc::new(AtomicBool::new(false));
        let error =
            play_pcm_stream_blocking(vec![Ok((Vec::new(), 24_000))], flag, || {}).unwrap_err();
        assert!(error.to_string().contains("可朗读"));
    }

    #[test]
    fn synthesis_error_is_propagated_without_device() {
        let flag = Arc::new(AtomicBool::new(false));
        let error = play_pcm_stream_blocking(vec![Err(anyhow::anyhow!("合成失败"))], flag, || {})
            .unwrap_err();
        assert_eq!(error.to_string(), "合成失败");
    }
}
