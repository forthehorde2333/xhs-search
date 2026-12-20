//! RAP（x-rap-param）生成器：xxHash32、明文 payload、gzip + 自研 S-box AES-128-ECB 加密与信封。
//!
//! 与本地参考实现 rap.js / rap_crypto.js 对齐；gzip 用 flate2（不要求与自研 deflate 逐字节一致）。

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::sign::aes::{aes_ecb_encrypt, aes_enc_block};
use crate::sign::deflate::gzip_compress;

pub use crate::sign::aes::SBOX;

/// 固定 AES-128 密钥（与 rap_crypto.js 的 AES_KEY 一致）。
pub const AES_KEY: &[u8; 16] = b"kqI1DTcwKX90ZtAy";

/// 随机 ASCII 字母表（与 rap.js 的 ALPHABET36 一致）。
pub const ALPHABET36: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// 默认请求前缀（api 非完整 URL 时拼在 //edith.xiaohongshu.com 之后）。
const DEFAULT_HOST: &str = "//edith.xiaohongshu.com";

/// xxHash32（标准 32 位变体，与参考实现逐字节一致）。
pub fn xxhash32(data: &[u8], seed: u32) -> u32 {
    const P1: u32 = 0x9E37_79B1;
    const P2: u32 = 0x85EB_CA77;
    const P3: u32 = 0xC2B2_AE3D;
    const P4: u32 = 0x27D4_EB2F;
    const P5: u32 = 0x1656_67B1;

    let len = data.len();
    let mut p = 0usize;
    let mut h: u32;
    if len >= 16 {
        let mut v1 = seed.wrapping_add(P1).wrapping_add(P2);
        let mut v2 = seed.wrapping_add(P2);
        let mut v3 = seed;
        let mut v4 = seed.wrapping_sub(P1);
        while p + 16 <= len {
            let l1 = u32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]);
            let l2 = u32::from_le_bytes([data[p + 4], data[p + 5], data[p + 6], data[p + 7]]);
            let l3 = u32::from_le_bytes([data[p + 8], data[p + 9], data[p + 10], data[p + 11]]);
            let l4 = u32::from_le_bytes([data[p + 12], data[p + 13], data[p + 14], data[p + 15]]);
            v1 = v1
                .wrapping_add(l1.wrapping_mul(P2))
                .rotate_left(13)
                .wrapping_mul(P1);
            v2 = v2
                .wrapping_add(l2.wrapping_mul(P2))
                .rotate_left(13)
                .wrapping_mul(P1);
            v3 = v3
                .wrapping_add(l3.wrapping_mul(P2))
                .rotate_left(13)
                .wrapping_mul(P1);
            v4 = v4
                .wrapping_add(l4.wrapping_mul(P2))
                .rotate_left(13)
                .wrapping_mul(P1);
            p += 16;
        }
        h = v1
            .rotate_left(1)
            .wrapping_add(v2.rotate_left(7))
            .wrapping_add(v3.rotate_left(12))
            .wrapping_add(v4.rotate_left(18));
    } else {
        h = seed.wrapping_add(P5);
    }
    h = h.wrapping_add(len as u32);
    while p + 4 <= len {
        let l = u32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]);
        h = h
            .wrapping_add(l.wrapping_mul(P3))
            .rotate_left(17)
            .wrapping_mul(P4);
        p += 4;
    }
    while p < len {
        h = h
            .wrapping_add((data[p] as u32).wrapping_mul(P5))
            .rotate_left(11)
            .wrapping_mul(P1);
        p += 1;
    }
    h ^= h >> 15;
    h = h.wrapping_mul(P2);
    h ^= h >> 13;
    h = h.wrapping_mul(P3);
    h ^= h >> 16;
    h
}

/// RAP 随机源：缺省用线程 RNG；测试可用 [`RapRng::from_bytes`] 注入确定字节。
///
/// 每次 [`build_rap`] 依次消耗：1 字节（mask）、16 字节（xorKey）、
/// 1 字节（nonce 长度桶）、nonceLen 字节（nonce）。
pub struct RapRng {
    bytes: Option<Vec<u8>>,
    pos: usize,
    ts: Option<u64>,
    encrypt_time_ms: Option<u32>,
}

impl RapRng {
    /// 使用线程 RNG 与当前时间。
    pub fn new() -> Self {
        RapRng {
            bytes: None,
            pos: 0,
            ts: None,
            encrypt_time_ms: None,
        }
    }

    /// 用注入字节构造（测试用，按消耗顺序读取）。
    pub fn from_bytes(bytes: impl Into<Vec<u8>>) -> Self {
        RapRng {
            bytes: Some(bytes.into()),
            pos: 0,
            ts: None,
            encrypt_time_ms: None,
        }
    }

    /// 固定 payload 时间戳（毫秒）。
    pub fn with_ts(mut self, ts: u64) -> Self {
        self.ts = Some(ts);
        self
    }

    /// 固定信封里的 encryptTimeMs。
    pub fn with_encrypt_time_ms(mut self, ms: u32) -> Self {
        self.encrypt_time_ms = Some(ms);
        self
    }

    fn fill(&mut self, out: &mut [u8]) {
        match &self.bytes {
            Some(b) => {
                let end = self.pos + out.len();
                assert!(
                    end <= b.len(),
                    "RapRng 注入字节不足: 需要 {end} 字节，仅有 {} 字节",
                    b.len()
                );
                out.copy_from_slice(&b[self.pos..end]);
                self.pos = end;
            }
            None => rand::fill(out),
        }
    }
}

impl Default for RapRng {
    fn default() -> Self {
        Self::new()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 按 alphabet36 把随机字节映射为 ASCII 字符。
fn ascii_from_bytes(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .map(|&b| ALPHABET36[(b % 36) as usize])
        .collect()
}

/// 构造明文 payload：16 字节头 + 掩码后的指纹（0x03eb 槽写入 url+body 的 xxHash32）。
pub fn build_payload(ts: u64, url: &str, body: &str, fingerprint: &[u8], mask: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(fingerprint.len() + 16);
    out.push(0x03);
    out.push(0xe8);
    out.extend_from_slice(&ts.to_be_bytes());
    out.push(0x03);
    out.push(0xe9);
    let verify = xxhash32(&[mask], 0);
    out.extend_from_slice(&verify.to_be_bytes());

    let mut body_unmasked = fingerprint.to_vec();
    let mut req_hash_off: Option<usize> = None;
    if body_unmasked.len() > 5 {
        for i in 0..body_unmasked.len() - 5 {
            if body_unmasked[i] == 0x03 && body_unmasked[i + 1] == 0xeb {
                req_hash_off = Some(i + 2);
                break;
            }
        }
    }
    if let Some(off) = req_hash_off {
        let req_hash = xxhash32(format!("{url}{body}").as_bytes(), 0);
        body_unmasked[off..off + 4].copy_from_slice(&req_hash.to_be_bytes());
    }
    out.extend(body_unmasked.iter().map(|&b| b ^ mask));
    out
}

/// gzip → 16 字节对齐填充 → XOR xorKey → AES-128-ECB（自研 S-box）。
///
/// 返回 `(encR, body, gzip_len)`；`encR = AES-ECB(xorKey)`。
/// 无 pad 时用 alphabet36 随机字符补 1..16 字节；有 pad 时直接拼接。
pub fn encrypt_payload(
    payload: &[u8],
    xor_key: &[u8; 16],
    mtime: u32,
    pad: Option<&[u8]>,
) -> (Vec<u8>, Vec<u8>, u32) {
    let gz = gzip_compress(payload, mtime);
    let gzip_len = gz.len() as u32;
    let mut padded = gz;
    match pad {
        Some(p) => padded.extend_from_slice(p),
        None => {
            let n = 16 - (padded.len() % 16);
            let pad_len = if n == 0 { 16 } else { n };
            let mut rand_bytes = [0u8; 16];
            rand::fill(&mut rand_bytes[..pad_len]);
            padded.extend(ascii_from_bytes(&rand_bytes[..pad_len]));
        }
    }
    let xored: Vec<u8> = padded
        .iter()
        .enumerate()
        .map(|(i, &b)| b ^ xor_key[i % 16])
        .collect();
    let body = aes_ecb_encrypt(&xored, AES_KEY, &SBOX);
    let enc_r = aes_enc_block(*xor_key, AES_KEY, &SBOX).to_vec();
    (enc_r, body, gzip_len)
}

/// 生成 x-rap-param：随机 mask/xorKey/nonce → payload → 加密 → 信封 → 标准 base64。
pub fn build_rap(api: &str, data: &str, fingerprint: &[u8], rng: &mut RapRng) -> String {
    let url = if api.starts_with("https://") || api.starts_with("http://") || api.starts_with("//")
    {
        api.to_string()
    } else {
        format!("{DEFAULT_HOST}{api}")
    };

    let mut b = [0u8; 1];
    rng.fill(&mut b);
    let mask = ALPHABET36[(b[0] % 36) as usize];

    let mut key_bytes = [0u8; 16];
    rng.fill(&mut key_bytes);
    let mut xor_key = [0u8; 16];
    xor_key.copy_from_slice(&ascii_from_bytes(&key_bytes));

    rng.fill(&mut b);
    let nonce_len = 4 + (b[0] as usize) / 86;
    let mut nonce_bytes = [0u8; 6];
    rng.fill(&mut nonce_bytes[..nonce_len]);
    let nonce = ascii_from_bytes(&nonce_bytes[..nonce_len]);

    let ts = rng.ts.unwrap_or_else(now_ms);
    let payload = build_payload(ts, &url, data, fingerprint, mask);

    let encrypt_start = Instant::now();
    let (enc_r, body, gzip_len) = encrypt_payload(&payload, &xor_key, 0, None);
    let encrypt_time_ms = rng.encrypt_time_ms.unwrap_or_else(|| {
        let ms = encrypt_start.elapsed().as_millis();
        if ms == 0 {
            1
        } else {
            ms.min(u32::MAX as u128) as u32
        }
    });

    let body_len = body.len();
    let mut env = vec![0u8; 60 + nonce_len + body_len];
    env[0] = 0x07;
    env[1] = 0x24;
    env[2] = 0x01;
    env[3] = nonce_len as u8;
    env[4..8].copy_from_slice(&1u32.to_be_bytes());
    env[8..12].copy_from_slice(&20u32.to_be_bytes());
    env[12..16].copy_from_slice(&((body_len as u32) + 4).to_be_bytes());
    env[20..24].copy_from_slice(&0x283du32.to_be_bytes());
    env[24..28].copy_from_slice(&encrypt_time_ms.to_be_bytes());
    // env[28..36] 保持 0
    env[36..36 + nonce_len].copy_from_slice(&nonce);
    env[36 + nonce_len..36 + nonce_len + 16].copy_from_slice(&enc_r);
    let len_off = 52 + nonce_len;
    env[len_off..len_off + 4].copy_from_slice(&16u32.to_be_bytes());
    let body_off = 56 + nonce_len;
    env[body_off..body_off + body_len].copy_from_slice(&body);
    let tail_off = body_off + body_len;
    env[tail_off..tail_off + 4].copy_from_slice(&gzip_len.to_be_bytes());
    let chk16 = xxhash32(&env[36..], 0);
    env[16..20].copy_from_slice(&chk16.to_be_bytes());

    STANDARD.encode(&env)
}
