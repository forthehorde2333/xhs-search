//! a1 / webId 生成（对齐参考实现 `generate_a1` / `generate_web_id`）。

use md5::{Digest, Md5};
use rand::{Rng, RngExt};

/// a1 随机段字符集：`a-z` + `1-9` + `0`（与 Python `_A1_CHARSET` 完全一致）。
pub const A1_CHARSET: &str = "abcdefghijklmnopqrstuvwxyz1234567890";

/// IEEE 802.3 CRC32（与 Python `binascii.crc32` 一致）。
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// `ts_hex(无 0x) + 30 个字符 + "50000"` 拼 crc32 十进制后截前 52 字符。
pub fn generate_a1<R: Rng + ?Sized>(now_ms: u64, rng: &mut R) -> String {
    let ts_hex = format!("{now_ms:x}");
    let charset = A1_CHARSET.as_bytes();
    let mut random_str = String::with_capacity(30);
    for _ in 0..30 {
        let idx = rng.random_range(0..charset.len());
        random_str.push(charset[idx] as char);
    }
    let a_part = format!("{ts_hex}{random_str}50000");
    let crc = crc32_ieee(a_part.as_bytes());
    let mut full = format!("{a_part}{crc}");
    full.truncate(52);
    full
}

/// webId = md5(a1) 小写 hex。
pub fn web_id(a1: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(a1.as_bytes());
    let out = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for b in out {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}
