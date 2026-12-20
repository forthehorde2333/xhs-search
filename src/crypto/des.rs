//! DES-ECB + ZeroPadding（对齐 CryptoJS `DES.encrypt(..., {mode: ECB, padding: ZeroPadding})`）。
//!
//! 参考 profile.js 把 UTF-8 base64 字符串按 Latin1（即 ASCII 字节）逐块加密；
//! 长度不是 8 的倍数时补零到下一个 8 字节块，已是 8 的倍数时不追加整块零。

use des::Des;
use des::cipher::{Block, BlockCipherEncrypt, KeyInit};

/// 把任意字节按 DES-ECB ZeroPadding 加密，返回密文字节。
pub fn encrypt_ecb_zero_padding(data: &[u8], key: &[u8; 8]) -> Vec<u8> {
    if data.is_empty() {
        return Vec::new();
    }
    let cipher = Des::new_from_slice(key).expect("DES key is 8 bytes");
    let pad_len = (8 - data.len() % 8) % 8;
    let mut out = Vec::with_capacity(data.len() + pad_len);
    let mut offset = 0;
    while offset < data.len() {
        let end = (offset + 8).min(data.len());
        let len = end - offset;
        let mut chunk = [0u8; 8];
        chunk[..len].copy_from_slice(&data[offset..end]);
        let mut block = Block::<Des>::default();
        block.copy_from_slice(&chunk);
        cipher.encrypt_block(&mut block);
        out.extend_from_slice(&block);
        offset = end;
    }
    out
}

/// 小写 hex 编码。
pub fn to_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_stays_empty() {
        assert!(encrypt_ecb_zero_padding(&[], b"zbp30y86").is_empty());
    }

    #[test]
    fn hex_lower_pads() {
        assert_eq!(to_hex_lower(&[0, 1, 0xab, 0xff]), "0001abff");
    }
}
