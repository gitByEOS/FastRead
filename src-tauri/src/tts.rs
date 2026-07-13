// Edge TTS WebSocket 合成：直连微软，注入 Edge UA/Origin/Cookie header 绕过 403
// 协议移植自 pages/edge-tts.js

use anyhow::{anyhow, Result};
use futures_util::{SinkExt, StreamExt};
use http::request::Request;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use crate::gec;

const MS_WSS: &str = "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1";
const OUTPUT_FORMAT: &str = "audio-24khz-48kbitrate-mono-mp3";
const EDGE_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0";
const EDGE_ORIGIN: &str = "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold";

/// 生成无连字符的小写 uuid（微软要求 32 位 hex）
fn request_id() -> String {
    Uuid::new_v4().simple().to_string()
}

/// 生成 16 字节随机 hex 大写作为 muid
fn gen_muid() -> String {
    let id = uuid::Uuid::new_v4();
    let bytes = id.as_bytes();
    bytes.iter().map(|b| format!("{:02X}", b)).collect()
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\'', "&apos;")
        .replace('"', "&quot;")
}

fn rate_to_ssml(rate: f32) -> String {
    let pct = ((rate - 1.0) * 1000.0).round() / 10.0;
    if pct == 0.0 {
        "+0%".into()
    } else if pct > 0.0 {
        format!("+{}%", pct)
    } else {
        format!("{}%", pct)
    }
}

fn build_ssml(text: &str, voice: &str, pitch: &str, rate: f32) -> String {
    format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='zh-CN'>\
         <voice name='{voice}'>\
         <prosody pitch='{pitch}' rate='{rate}'>{text}</prosody>\
         </voice></speak>",
        voice = voice,
        pitch = pitch,
        rate = rate_to_ssml(rate),
        text = escape_xml(text)
    )
}

/// JS 风格时间戳（edge-tts 协议要求，非 ISO）
fn date_to_string() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let secs = now.as_secs() as i64;
    // 用 chrono-free 方式：直接算 UTC
    let (year, month, day, hour, min, sec, wday) = unix_to_utc(secs);
    let days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{} {} {:02} {} {:02}:{:02}:{:02} GMT+0000 (Coordinated Universal Time)",
        days[wday],
        months[month - 1],
        day,
        year,
        hour,
        min,
        sec
    )
}

/// unix 秒 → UTC 各分量（含星期，0=Sun）
fn unix_to_utc(secs: i64) -> (i32, usize, u32, u32, u32, u32, usize) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = (rem / 3600) as u32;
    let min = ((rem % 3600) / 60) as u32;
    let sec = (rem % 60) as u32;
    let wday = ((days + 4) % 7) as usize; // 1970-01-01 是周四(4)
                                          // 公历换算
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097); // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as usize; // [1, 12]
    let year = (if m <= 2 { y + 1 } else { y }) as i32;
    (year, m, d, hour, min, sec, wday)
}

fn build_config_message(payload: &str) -> String {
    format!(
        "X-Timestamp:{}\r\n\
         Content-Type:application/json; charset=utf-8\r\n\
         Path:speech.config\r\n\r\n\
         {}\r\n",
        date_to_string(),
        payload
    )
}

fn build_ssml_message(req_id: &str, ssml: &str) -> String {
    format!(
        "X-RequestId:{}\r\n\
         Content-Type:application/ssml+xml\r\n\
         X-Timestamp:{}Z\r\n\
         Path:ssml\r\n\r\n\
         {}",
        req_id,
        date_to_string(),
        ssml
    )
}

/// 合成：返回完整 mp3 字节。cancel 为真时提前中止。
pub async fn synthesize(
    text: &str,
    voice: &str,
    pitch: &str,
    rate: f32,
    cancel: Arc<AtomicBool>,
) -> Result<Vec<u8>> {
    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("已取消"));
    }

    let conn_id = request_id();
    let gec = gec::generate_sec_ms_gec();
    let ws_url = format!(
        "{}?TrustedClientToken={}&ConnectionId={}&Sec-MS-GEC={}&Sec-MS-GEC-Version={}",
        MS_WSS,
        gec::trusted_token(),
        conn_id,
        gec,
        gec::gec_version()
    );

    // 构造带自定义 header 的请求
    let mut req: Request<()> = ws_url.into_client_request()?;
    let headers = req.headers_mut();
    headers.insert("User-Agent", EDGE_UA.parse()?);
    headers.insert("Origin", EDGE_ORIGIN.parse()?);
    headers.insert("Pragma", "no-cache".parse()?);
    headers.insert("Cache-Control", "no-cache".parse()?);
    headers.insert("Cookie", format!("muid={};", gen_muid()).parse()?);

    let (ws_stream, _resp) = tokio_tungstenite::connect_async(req).await?;
    let (mut write, mut read) = ws_stream.split();

    // 1. speech.config
    let config_payload = serde_json::json!({
        "context": {
            "synthesis": {
                "audio": {
                    "metadataoptions": {
                        "sentenceBoundaryEnabled": "false",
                        "wordBoundaryEnabled": "false"
                    },
                    "outputFormat": OUTPUT_FORMAT
                }
            }
        }
    })
    .to_string();
    write
        .send(Message::Text(build_config_message(&config_payload).into()))
        .await?;

    // 2. ssml
    let ssml = build_ssml(text, voice, pitch, rate);
    write
        .send(Message::Text(
            build_ssml_message(&request_id(), &ssml).into(),
        ))
        .await?;

    let mut chunks: Vec<u8> = Vec::new();

    while let Some(msg) = read.next().await {
        if cancel.load(Ordering::Relaxed) {
            let _ = write.close().await;
            return Err(anyhow!("已取消"));
        }
        // 连接异常断开时，若已收音频则视为完成（MS 有时不发 turn.end 直接重置）
        let msg = match msg {
            Ok(m) => m,
            Err(_) => break,
        };
        let bytes: Vec<u8> = match msg {
            Message::Text(t) => t.as_bytes().to_vec(),
            Message::Binary(b) => b.to_vec(),
            Message::Close(_) => break,
            _ => continue,
        };
        if bytes.len() < 2 {
            continue;
        }
        let header_len = ((bytes[0] as usize) << 8) | bytes[1] as usize;
        if 2 + header_len > bytes.len() {
            continue;
        }
        let header = String::from_utf8_lossy(&bytes[2..2 + header_len]);
        let body = &bytes[2 + header_len..];

        if header.contains("Path:audio") {
            // 0 字节 audio 是结束标记（MS 有时不发 turn.end）
            if body.is_empty() && !chunks.is_empty() {
                return Ok(chunks);
            }
            chunks.extend_from_slice(body);
        } else if header.contains("Path:turn.end") {
            return Ok(chunks);
        } else if header.contains("Path:turn.start") {
            let text = String::from_utf8_lossy(body);
            if text.contains("AuthenticationFailed")
                || text.contains("Unauthorized")
                || text.contains("Forbidden")
            {
                return Err(anyhow!("微软服务鉴权失败，可能是网络或地区限制"));
            }
        }
    }

    if chunks.is_empty() {
        Err(anyhow!("连接已关闭，合成未完成"))
    } else {
        Ok(chunks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    /// 真实合成+播放端到端测试：需联网，默认忽略
    /// 运行：cargo test -- --ignored real_synthesize
    #[tokio::test]
    #[ignore]
    async fn real_synthesize_and_play() {
        let stop = Arc::new(AtomicBool::new(false));
        let mp3 = synthesize(
            "你好，这是语音朗读测试，确认端到端流程通畅。",
            "zh-CN-XiaoxiaoNeural",
            "-6Hz",
            1.0,
            stop,
        )
        .await
        .expect("合成失败");
        assert!(mp3.len() > 1000, "mp3 字节数过少：{}", mp3.len());
        println!("mp3 bytes: {}", mp3.len());
        player::play_blocking(mp3, Arc::new(AtomicBool::new(false))).expect("播放失败");
    }
}
