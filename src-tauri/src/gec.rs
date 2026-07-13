// Sec-MS-GEC token 生成：对齐 edge-tts 协议
// unix秒 + WIN_EPOCH → 对齐5分钟 → 转100ns → SHA-256(向上取整 + TrustedToken)

use sha2::{Digest, Sha256};

const TRUSTED_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
const WIN_EPOCH: u64 = 116_444_73600;
const ALIGN_SECONDS: u64 = 300;

pub fn gec_version() -> &'static str {
    "1-143.0.3650.75"
}

pub fn trusted_token() -> &'static str {
    TRUSTED_TOKEN
}

/// 生成 Sec-MS-GEC：返回大写 hex
pub fn generate_sec_ms_gec() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut ticks = now + WIN_EPOCH;
    ticks -= ticks % ALIGN_SECONDS;
    ticks *= 10_000_000; // 转 100ns

    let mut hasher = Sha256::new();
    hasher.update(format!("{}{}", ticks, TRUSTED_TOKEN).as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{:02X}", b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gec_is_64_hex_upper() {
        let gec = generate_sec_ms_gec();
        assert_eq!(gec.len(), 64);
        assert!(gec
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
    }
}
