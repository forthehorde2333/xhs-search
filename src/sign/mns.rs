//! mns0301 签名核心：明文打包、dsf 哈希、自定义 Base64/Base58 与密钥流异或。
//!
//! 字段布局与运算细节对齐本地 mns.js（`xhs_core/js/mns.js`），
//! 所有 32 位运算均按 JS 的 `| 0` 语义做回绕。

use md5::{Digest, Md5};
use std::sync::OnceLock;

use crate::signcfg::{MNS_0101_KEYSTREAM_JSON, MNS_KEYSTREAMS_JSON};

/// mns0301 自定义 Base64 字母表（与 mns.js 的 ALPHABET 一致）。
pub const ALPHABET: &[u8; 64] = b"MfgqrsbcyzPQRStuvC7mn501HIJBo2DEFTKdeNOwxWXYZap89+/A4UVLhijkl63G";

/// mns0101 自定义 Base58 字母表（与 mns.js 的 MNS0101_ALPHABET 一致）。
pub const MNS0101_ALPHABET: &[u8; 58] =
    b"NOPQRStuvwxWXYZabcyz012DEFTKLMdefghijkl4563GHIJBC7mnop89+/";

/// mns0301 签名输入。
#[derive(Debug, Clone)]
pub struct PackInput {
    pub api: String,
    pub data: String,
    /// `full_len` 为 0 时按 `api + data` 的 UTF-8 字节长度计算（对应 mns.js 缺省路径）。
    pub full_len: usize,
    pub a1: String,
    pub app_id: String,
    pub device_tag: String,
    pub version: u32,
    pub ts: u64,
    pub loadts: u64,
    pub seq: u32,
    pub env_const: u32,
    pub env_fp_tail: [u8; 14],
}

fn md5_bytes(s: &[u8]) -> [u8; 16] {
    let mut hasher = Md5::new();
    hasher.update(s);
    let out = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&out);
    bytes
}

fn le32(n: u32) -> [u8; 4] {
    n.to_le_bytes()
}

fn le64(n: u64) -> [u8; 8] {
    n.to_le_bytes()
}

/// mns.js 的 rotl：`(((x << r) | 0) + (x >>> (32 - r))) | 0`（加法而非按位或）。
fn rotl(x: u32, r: u32) -> u32 {
    x.wrapping_shl(r).wrapping_add(x >> (32 - r))
}

/// 4-lane ARX 哈希（对应 mns.js 的 dsf()）。
pub fn dsf(data: &[u8]) -> [u8; 16] {
    let len = data.len() as u32;
    let mut h1 = 0x6d2b79f5u32 ^ len;
    let mut h2 = 0x1b873593u32 ^ (len << 8);
    let mut h3 = 0x85ebca6bu32 ^ (len << 16);
    let mut h4 = 0xc2b2ae35u32 ^ (len << 24);
    let mut i = 0usize;
    while i + 8 <= data.len() {
        let w0 = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let w1 = u32::from_le_bytes([data[i + 4], data[i + 5], data[i + 6], data[i + 7]]);
        h1 = rotl(h1.wrapping_add(w0) ^ h3, 7);
        h2 = rotl((h2 ^ w0).wrapping_add(h4), 11);
        h3 = rotl(h3.wrapping_add(w1) ^ h1, 13);
        h4 = rotl((h4 ^ w1).wrapping_add(h2), 17);
        i += 8;
    }
    h1 ^= len;
    h2 ^= h1;
    h3 = h3.wrapping_add(h2);
    h4 ^= h3;
    h1 = rotl(h1, 9);
    h2 = rotl(h2, 13);
    h3 = rotl(h3, 17);
    h4 = rotl(h4, 19);
    h1 = h1.wrapping_add(h3);
    h2 ^= h4;
    h3 = h3.wrapping_add(h1);
    h4 ^= h2;
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&h1.to_le_bytes());
    out[4..8].copy_from_slice(&h2.to_le_bytes());
    out[8..12].copy_from_slice(&h3.to_le_bytes());
    out[12..16].copy_from_slice(&h4.to_le_bytes());
    out
}

/// 环境指纹：`[1, version_key ^ 115] ++ tail`。
pub fn env_fp(version_key: u8, tail: &[u8; 14]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16);
    out.push(1);
    out.push(version_key ^ 115);
    out.extend_from_slice(tail);
    out
}

/// 自定义 Base64（对应 mns.js 的 base64Custom()）。
pub fn base64_custom(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied();
        let b2 = chunk.get(2).copied();
        out.push(ALPHABET[(b0 >> 2) as usize] as char);
        out.push(ALPHABET[(((b0 & 3) << 4) | (b1.unwrap_or(0) >> 4)) as usize] as char);
        let Some(b1) = b1 else {
            out.push_str("==");
            break;
        };
        out.push(ALPHABET[(((b1 & 15) << 2) | (b2.unwrap_or(0) >> 6)) as usize] as char);
        let Some(b2) = b2 else {
            out.push('=');
            break;
        };
        out.push(ALPHABET[(b2 & 63) as usize] as char);
    }
    out
}

/// 自定义 Base58（对应 mns.js 的 base58Custom()）：大端数值除 58，前导零编码为 `1`。
pub fn base58_custom(bytes: &[u8]) -> String {
    let zeros = bytes.iter().take_while(|&&b| b == 0).count();
    let mut value: Vec<u8> = bytes[zeros..].to_vec();
    let mut digits: Vec<u8> = Vec::new();
    while !value.is_empty() {
        let mut rem: u32 = 0;
        let mut quotient: Vec<u8> = Vec::with_capacity(value.len());
        for &b in &value {
            let cur = (rem << 8) | b as u32;
            let q = (cur / 58) as u8;
            rem = cur % 58;
            if !quotient.is_empty() || q != 0 {
                quotient.push(q);
            }
        }
        digits.push(rem as u8);
        value = quotient;
    }
    let mut out = String::with_capacity(zeros + digits.len());
    for _ in 0..zeros {
        out.push('1');
    }
    for &d in digits.iter().rev() {
        out.push(MNS0101_ALPHABET[d as usize] as char);
    }
    out
}

/// 明文打包（对应 mns.js 的 packPlaintext()）。
///
/// 来自 cookies / 环境的可变字段（a1、appId、deviceTag）长度超 255 时返回 Err，
/// 不 panic；常量表本身仍用 assert 守住。
pub fn pack_plaintext(p: &PackInput) -> Result<Vec<u8>, String> {
    let version = p.version;
    let v_key = (version & 0xff) as u8;
    // mns.js: `String(p.appId || 'xhs-pc-web')` 与 `String(p.deviceTag || p.dsn || 'a3')`。
    let app_id = if p.app_id.is_empty() {
        "xhs-pc-web"
    } else {
        p.app_id.as_str()
    };
    let device_tag = if p.device_tag.is_empty() {
        "a3"
    } else {
        p.device_tag.as_str()
    };
    let full = format!("{}{}", p.api, p.data);
    let full_len = if p.full_len != 0 {
        p.full_len as u32
    } else {
        full.len() as u32
    };
    let md5full = md5_bytes(full.as_bytes());
    let md5api = md5_bytes(p.api.as_bytes());

    let raw_ds_sig: [u8; 16] = if device_tag == "nop" {
        md5api
    } else {
        let mut input = Vec::with_capacity(24);
        input.extend_from_slice(&le64(p.ts));
        input.extend_from_slice(&md5api);
        dsf(&input)
    };
    let ds_sig: Vec<u8> = raw_ds_sig.iter().map(|b| b ^ v_key).collect();

    let mut out = Vec::with_capacity(160);
    out.extend_from_slice(&[121, 104, 96, 41]);
    out.extend_from_slice(&le32(version));
    out.extend_from_slice(&le64(p.ts));
    out.extend_from_slice(&le64(p.loadts));
    out.extend_from_slice(&le32(p.seq));
    out.extend_from_slice(&le32(p.env_const));
    out.extend_from_slice(&le32(full_len));
    out.extend(md5full[0..8].iter().map(|b| b ^ v_key));
    // mns.js 用 `p.a1.length`（JS 字符串长度，UTF-16 code units）作长度字节，
    // 随后写入 UTF-8 字节；ASCII a1 时二者相等。
    let a1_len = p.a1.encode_utf16().count();
    if a1_len > 255 {
        return Err(format!("mns a1 too long: {a1_len} > 255"));
    }
    out.push(a1_len as u8);
    out.extend_from_slice(p.a1.as_bytes());
    let app_bytes = app_id.as_bytes();
    if app_bytes.len() > 255 {
        return Err(format!("mns appId too long: {} > 255", app_bytes.len()));
    }
    out.push(app_bytes.len() as u8);
    out.extend_from_slice(app_bytes);
    out.extend_from_slice(&env_fp(v_key, &p.env_fp_tail));
    let tag_bytes = device_tag.as_bytes();
    if tag_bytes.len() > 255 {
        return Err(format!("mns deviceTag too long: {} > 255", tag_bytes.len()));
    }
    out.push(tag_bytes.len() as u8);
    out.extend_from_slice(tag_bytes);
    out.push(16);
    out.extend_from_slice(&ds_sig);
    Ok(out)
}

fn keystream() -> &'static [u8] {
    static KEYSTREAM: OnceLock<Vec<u8>> = OnceLock::new();
    KEYSTREAM.get_or_init(|| {
        let v: serde_json::Value =
            serde_json::from_str(MNS_KEYSTREAMS_JSON).expect("invalid mns_keystreams.json");
        let b64 = v["b64"].as_str().expect("mns_keystreams.json missing b64");
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("invalid mns keystream base64")
    })
}

/// mns0301 签名：`"mns0301_" + base64_custom(pack ^ KEYSTREAM)`。
pub fn sign_mns0301(p: &PackInput) -> Result<String, String> {
    let plain = pack_plaintext(p)?;
    let ks = keystream();
    if plain.len() > ks.len() {
        return Err(format!(
            "mns keystream too short: {} < {}",
            ks.len(),
            plain.len()
        ));
    }
    let cipher: Vec<u8> = plain.iter().enumerate().map(|(i, b)| b ^ ks[i]).collect();
    Ok(format!("mns0301_{}", base64_custom(&cipher)))
}

fn keystream_0101() -> &'static [u8] {
    static KEYSTREAM: OnceLock<Vec<u8>> = OnceLock::new();
    KEYSTREAM.get_or_init(|| {
        let v: serde_json::Value =
            serde_json::from_str(MNS_0101_KEYSTREAM_JSON).expect("invalid mns_0101_keystream.json");
        let b64 = v["b64"].as_str().expect("mns_0101_keystream.json missing b64");
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("invalid mns0101 keystream base64")
    })
}

/// mns0101 签名：`"mns0101_" + base58_custom(pack ^ MNS0101_KEYSTREAM)`。
pub fn sign_mns0101(p: &PackInput) -> Result<String, String> {
    let plain = pack_plaintext(p)?;
    let ks = keystream_0101();
    if plain.len() > ks.len() {
        return Err(format!(
            "mns0101 keystream too short: {} < {}",
            ks.len(),
            plain.len()
        ));
    }
    let cipher: Vec<u8> = plain.iter().enumerate().map(|(i, b)| b ^ ks[i]).collect();
    Ok(format!("mns0101_{}", base58_custom(&cipher)))
}

const MNS0201_DELTA: u32 = 1_013_904_243;
const MNS0201_KEY_STR: &str = "e6483ca2a1eed5e3";

fn to_words_le(bytes: &[u8], include_length: bool) -> Vec<u32> {
    let e = bytes.len();
    let mut a = e >> 2;
    if e & 3 != 0 {
        a += 1;
    }
    let mut t = vec![0u32; if include_length { a + 1 } else { a }];
    if include_length {
        t[a] = e as u32;
    }
    for (o, &b) in bytes.iter().enumerate() {
        t[o >> 2] |= (b as u32) << ((o & 3) << 3);
    }
    t
}

fn from_words_le(r: &[u32], include_length: bool) -> Vec<u8> {
    let t = r.len();
    let mut a = t << 2;
    if include_length {
        let e = r[t - 1] as usize;
        a -= 4;
        if e < a.saturating_sub(3) || e > a {
            return Vec::new();
        }
        a = e;
    }
    let mut f = vec![0u8; a];
    for (i, slot) in f.iter_mut().enumerate() {
        *slot = ((r[i >> 2] >> ((i & 3) << 3)) & 0xff) as u8;
    }
    f
}

fn mns_key_words() -> [u32; 4] {
    let mut kb = MNS0201_KEY_STR.as_bytes().to_vec();
    if kb.len() < 16 {
        kb.resize(16, 0);
    }
    let words = to_words_le(&kb, false);
    let mut out = [0u32; 4];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = words.get(i).copied().unwrap_or(0);
    }
    out
}

fn xxtea_mx(sum: u32, y: u32, z: u32, p: usize, e: u32, k: &[u32; 4]) -> u32 {
    let idx = ((p & 3) as u32 ^ e) as usize;
    ((z >> 5) ^ (y << 2)).wrapping_add((y >> 3) ^ (z << 4))
        ^ (sum ^ y).wrapping_add(k[idx] ^ z)
}

fn xxtea_encrypt(v: &mut [u32], k: &[u32; 4]) {
    let n = v.len();
    if n < 2 {
        return;
    }
    let nn = n - 1;
    let mut rounds = 6 + 52 / n as u32;
    let mut sum: u32 = 0;
    let mut z = v[nn];
    while rounds > 0 {
        rounds -= 1;
        sum = sum.wrapping_add(MNS0201_DELTA);
        let e = (sum >> 2) & 3;
        for p in 0..nn {
            let y = v[p + 1];
            v[p] = v[p].wrapping_add(xxtea_mx(sum, y, z, p, e, k));
            z = v[p];
        }
        let y = v[0];
        v[nn] = v[nn].wrapping_add(xxtea_mx(sum, y, z, nn, e, k));
        z = v[nn];
    }
}

fn encrypt_0201(pack: &[u8]) -> Vec<u8> {
    let kw = mns_key_words();
    let mut words = to_words_le(pack, true);
    xxtea_encrypt(&mut words, &kw);
    from_words_le(&words, false)
}

/// mns0201 签名：`"mns0201_" + base64_custom(xxtea(pack))`。
pub fn sign_mns0201(p: &PackInput) -> Result<String, String> {
    let plain = pack_plaintext(p)?;
    let cipher = encrypt_0201(&plain);
    Ok(format!("mns0201_{}", base64_custom(&cipher)))
}
