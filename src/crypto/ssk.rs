//! web_ssk：X25519 握手与 AES-256-GCM 解出 SSK。
//!
//! 对齐参考实现 `web_ssk.js`：客户端生成 X25519 密钥对，服务端用
//! `SERVER_PUBLIC_KEY` 对应的私钥派生共享密钥并返回加密的 SSK。

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};

/// 服务端 X25519 公钥（base64，32 字节）。
pub const SERVER_PUBLIC_KEY: &str = "Kr0iygsCu3inYJNXCL4k4JuzaYQ2afI1xbwc7BH6sm8=";

/// 由 32 字节私钥派生 32 字节公钥（X25519 basepoint 乘法）。
pub fn public_key_from_private(private: [u8; 32]) -> [u8; 32] {
    x25519(private, X25519_BASEPOINT_BYTES)
}

/// 生成 X25519 握手：返回 `(private_key_base64, client_public_key_base64)`，
/// 两者都是 raw 32 字节的 base64。
pub fn create_handshake() -> (String, String) {
    let mut private = [0u8; 32];
    rand::fill(&mut private);
    let public = public_key_from_private(private);
    (B64.encode(private), B64.encode(public))
}

fn decode_key(text: &str, what: &str) -> Result<[u8; 32], String> {
    let raw = B64
        .decode(text.trim())
        .map_err(|e| format!("{what} base64 decode failed: {e}"))?;
    if raw.len() != 32 {
        return Err(format!("X25519 {what} must be 32 bytes"));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&raw);
    Ok(out)
}

/// 用客户端私钥与服务端公钥派生共享密钥，解密服务端返回的 `ssk`。
///
/// `encrypted_ssk` 布局：nonce(12) || ciphertext || tag(16)，整体 base64。
/// 明文至少 32 字节，返回明文的 base64。
pub fn accept_ssk(
    private_key_b64: &str,
    encrypted_ssk_b64: &str,
    server_public_key_b64: &str,
) -> Result<String, String> {
    let private = decode_key(private_key_b64, "private key")?;
    let server_public = decode_key(server_public_key_b64, "public key")?;
    let shared = x25519(private, server_public);

    let encrypted = B64
        .decode(encrypted_ssk_b64.trim())
        .map_err(|e| format!("encrypted SSK base64 decode failed: {e}"))?;
    if encrypted.len() < 12 + 16 {
        return Err("encrypted SSK is truncated".to_string());
    }
    let nonce = &encrypted[..12];
    let ciphertext_and_tag = &encrypted[12..];
    let cipher = Aes256Gcm::new_from_slice(&shared)
        .map_err(|_| "acceptSsk: invalid shared secret length".to_string())?;
    let nonce = aes_gcm::Nonce::from_slice(nonce);
    let plain = cipher
        .decrypt(nonce, ciphertext_and_tag)
        .map_err(|_| "acceptSsk: failed to decrypt SSK".to_string())?;
    if plain.len() < 32 {
        return Err("decrypted SSK is too short".to_string());
    }
    Ok(B64.encode(plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_key_is_32_bytes() {
        assert_eq!(B64.decode(SERVER_PUBLIC_KEY).unwrap().len(), 32);
    }

    #[test]
    fn handshake_roundtrip_shared_secret_matches() {
        let (private_b64, public_b64) = create_handshake();
        let private: [u8; 32] = B64.decode(private_b64).unwrap().try_into().unwrap();
        let public: [u8; 32] = B64.decode(public_b64).unwrap().try_into().unwrap();
        let mut peer_private = [0u8; 32];
        rand::fill(&mut peer_private);
        let peer_public = public_key_from_private(peer_private);
        assert_eq!(x25519(private, peer_public), x25519(peer_private, public));
    }
}
