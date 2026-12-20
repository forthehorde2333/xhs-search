//! AES-128 单块与 ECB，S-box 可替换（RAP 使用小红书自研 S-box）。
//!
//! 除 S-box 外其余步骤（密钥扩展、ShiftRows、MixColumns、Rcon）与标准 AES-128 相同，
//! 与本地参考 aes_encrypt.js / aes_decrypt.js 逐字节一致。

/// 小红书自研 S-box（与 rap_crypto.js 的 SBOX 一致）。
pub const SBOX: [u8; 256] = [
    122, 1, 88, 224, 80, 78, 2, 121, 29, 75, 83, 218, 107, 72, 212, 82, 237, 119, 18, 33, 20, 21,
    236, 16, 24, 229, 185, 241, 12, 8, 252, 125, 249, 205, 181, 200, 230, 55, 38, 135, 86, 186,
    184, 43, 173, 240, 104, 247, 139, 141, 211, 94, 54, 77, 46, 146, 49, 130, 242, 41, 112, 61, 45,
    215, 182, 64, 178, 67, 68, 128, 120, 210, 13, 73, 74, 9, 99, 108, 7, 58, 158, 213, 6, 198, 225,
    98, 244, 52, 36, 89, 169, 87, 42, 0, 62, 23, 44, 10, 26, 66, 250, 147, 190, 220, 245, 179, 106,
    19, 232, 3, 199, 151, 187, 115, 118, 134, 227, 70, 114, 71, 208, 5, 76, 56, 124, 31, 129, 171,
    117, 81, 235, 243, 50, 116, 17, 143, 132, 137, 156, 113, 34, 126, 157, 207, 63, 145, 105, 101,
    60, 109, 150, 162, 152, 153, 51, 57, 154, 202, 195, 159, 160, 188, 228, 163, 164, 84, 127, 167,
    168, 4, 111, 93, 172, 183, 39, 175, 176, 40, 65, 174, 180, 110, 11, 27, 223, 142, 48, 177, 254,
    144, 97, 96, 192, 203, 92, 14, 239, 22, 131, 234, 32, 233, 201, 85, 196, 69, 133, 204, 30, 170,
    103, 138, 123, 53, 214, 25, 216, 217, 194, 219, 148, 221, 28, 222, 166, 255, 248, 191, 91, 90,
    15, 231, 193, 189, 209, 102, 197, 37, 238, 140, 226, 95, 136, 161, 59, 165, 246, 206, 149, 47,
    100, 35, 251, 253, 79, 155,
];

const RCON: [u8; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];

/// GF(2^8) 乘法（AES 多项式 0x11b）。
fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            r ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    r
}

/// 密钥扩展，返回 11 个轮密钥（每个 16 字节，列主序）。
fn key_expand(key: &[u8; 16], sbox: &[u8; 256]) -> [[u8; 16]; 11] {
    let mut w = [[0u8; 4]; 44];
    for i in 0..4 {
        w[i] = [key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]];
    }
    for i in 4..44 {
        let mut t = w[i - 1];
        if i % 4 == 0 {
            t = [
                sbox[t[1] as usize],
                sbox[t[2] as usize],
                sbox[t[3] as usize],
                sbox[t[0] as usize],
            ];
            t[0] ^= RCON[i / 4 - 1];
        }
        for j in 0..4 {
            w[i][j] = w[i - 4][j] ^ t[j];
        }
    }
    // 与 state 相同布局：rk[round][r * 4 + c] = w[round * 4 + c][r]
    let mut rk = [[0u8; 16]; 11];
    for round in 0..11 {
        for c in 0..4 {
            for r in 0..4 {
                rk[round][r * 4 + c] = w[round * 4 + c][r];
            }
        }
    }
    rk
}

fn add_round_key(s: &mut [u8; 16], rk: &[u8; 16]) {
    for i in 0..16 {
        s[i] ^= rk[i];
    }
}

/// AES-128 单块加密（S-box 可替换）。
///
/// 输入输出均为 16 字节；内部状态按列主序排列，与参考实现一致。
pub fn aes_enc_block(pt: [u8; 16], key: &[u8; 16], sbox: &[u8; 256]) -> [u8; 16] {
    let rk = key_expand(key, sbox);
    // state[r * 4 + c] = pt[c * 4 + r]
    let mut s = [0u8; 16];
    for c in 0..4 {
        for r in 0..4 {
            s[r * 4 + c] = pt[c * 4 + r];
        }
    }
    add_round_key(&mut s, &rk[0]);
    for round in 1..=10 {
        for b in s.iter_mut() {
            *b = sbox[*b as usize];
        }
        let t = s;
        for r in 1..4 {
            for c in 0..4 {
                s[r * 4 + c] = t[r * 4 + (c + r) % 4];
            }
        }
        if round < 10 {
            let o = s;
            for c in 0..4 {
                let a0 = o[c];
                let a1 = o[4 + c];
                let a2 = o[8 + c];
                let a3 = o[12 + c];
                s[c] = gf_mul(a0, 2) ^ gf_mul(a1, 3) ^ a2 ^ a3;
                s[4 + c] = a0 ^ gf_mul(a1, 2) ^ gf_mul(a2, 3) ^ a3;
                s[8 + c] = a0 ^ a1 ^ gf_mul(a2, 2) ^ gf_mul(a3, 3);
                s[12 + c] = gf_mul(a0, 3) ^ a1 ^ a2 ^ gf_mul(a3, 2);
            }
        }
        add_round_key(&mut s, &rk[round]);
    }
    let mut out = [0u8; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = s[r * 4 + c];
        }
    }
    out
}

/// 由 S-box 求逆 S-box。
fn inv_sbox_of(sbox: &[u8; 256]) -> [u8; 256] {
    let mut inv = [0u8; 256];
    for (i, &v) in sbox.iter().enumerate() {
        inv[v as usize] = i as u8;
    }
    inv
}

/// AES-128 单块解密（与 aes_enc_block 配套，S-box 可替换）。
pub fn aes_dec_block(ct: [u8; 16], key: &[u8; 16], sbox: &[u8; 256]) -> [u8; 16] {
    let inv = inv_sbox_of(sbox);
    let rk = key_expand(key, sbox);
    let mut s = [0u8; 16];
    for c in 0..4 {
        for r in 0..4 {
            s[r * 4 + c] = ct[c * 4 + r];
        }
    }
    add_round_key(&mut s, &rk[10]);
    for round in (0..10).rev() {
        let t = s;
        for r in 1..4 {
            for c in 0..4 {
                s[r * 4 + c] = t[r * 4 + (c + 4 - r) % 4];
            }
        }
        for b in s.iter_mut() {
            *b = inv[*b as usize];
        }
        add_round_key(&mut s, &rk[round]);
        if round > 0 {
            let o = s;
            for c in 0..4 {
                let a0 = o[c];
                let a1 = o[4 + c];
                let a2 = o[8 + c];
                let a3 = o[12 + c];
                s[c] = gf_mul(a0, 14) ^ gf_mul(a1, 11) ^ gf_mul(a2, 13) ^ gf_mul(a3, 9);
                s[4 + c] = gf_mul(a0, 9) ^ gf_mul(a1, 14) ^ gf_mul(a2, 11) ^ gf_mul(a3, 13);
                s[8 + c] = gf_mul(a0, 13) ^ gf_mul(a1, 9) ^ gf_mul(a2, 14) ^ gf_mul(a3, 11);
                s[12 + c] = gf_mul(a0, 11) ^ gf_mul(a1, 13) ^ gf_mul(a2, 9) ^ gf_mul(a3, 14);
            }
        }
    }
    let mut out = [0u8; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = s[r * 4 + c];
        }
    }
    out
}

/// AES-128-ECB 加密任意长度数据（长度须为 16 的倍数）。
pub fn aes_ecb_encrypt(data: &[u8], key: &[u8; 16], sbox: &[u8; 256]) -> Vec<u8> {
    assert_eq!(
        data.len() % 16,
        0,
        "AES-ECB input length must be a multiple of 16"
    );
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(16) {
        let mut block = [0u8; 16];
        block.copy_from_slice(chunk);
        out.extend_from_slice(&aes_enc_block(block, key, sbox));
    }
    out
}

/// AES-128-ECB 解密任意长度数据（长度须为 16 的倍数）。
pub fn aes_ecb_decrypt(data: &[u8], key: &[u8; 16], sbox: &[u8; 256]) -> Vec<u8> {
    assert_eq!(
        data.len() % 16,
        0,
        "AES-ECB input length must be a multiple of 16"
    );
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(16) {
        let mut block = [0u8; 16];
        block.copy_from_slice(chunk);
        out.extend_from_slice(&aes_dec_block(block, key, sbox));
    }
    out
}
