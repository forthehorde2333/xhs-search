use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use xhs_search_rs::sign::aes::{aes_dec_block, aes_ecb_decrypt, aes_enc_block};
use xhs_search_rs::sign::deflate::{gzip_compress, gzip_decompress};
use xhs_search_rs::sign::rap::{
    AES_KEY, ALPHABET36, RapRng, SBOX, build_payload, build_rap, encrypt_payload, xxhash32,
};
use xhs_search_rs::signcfg::RAP_FINGERPRINT_TEMPLATE_JSON;

fn template_fp() -> Vec<u8> {
    let v: Value = serde_json::from_str(RAP_FINGERPRINT_TEMPLATE_JSON).unwrap();
    let hex = v["bodyUnmaskedHex"].as_str().unwrap();
    assert_eq!(hex.len(), 438);
    hex_to_bytes(hex)
}

fn hex_to_bytes(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn bytes_to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn be32(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// 测试用解密：encR → xorKey，body → XOR 还原 padded → 取前 gzipLen 字节 gunzip。
fn decrypt_payload(enc_r: &[u8], body: &[u8], gzip_len: u32) -> (Vec<u8>, Vec<u8>) {
    let xor_key = aes_ecb_decrypt(enc_r, AES_KEY, &SBOX);
    let xored = aes_ecb_decrypt(body, AES_KEY, &SBOX);
    let padded: Vec<u8> = xored
        .iter()
        .enumerate()
        .map(|(i, &b)| b ^ xor_key[i % 16])
        .collect();
    let gz = &padded[..gzip_len as usize];
    let plain = gzip_decompress(gz).unwrap();
    (padded, plain)
}

struct DecodedRap {
    env: Vec<u8>,
    xor_key: Vec<u8>,
    nonce: Vec<u8>,
    gzip_len: u32,
    body: Vec<u8>,
    plaintext: Vec<u8>,
}

fn decode_rap(rap: &str) -> DecodedRap {
    let env = STANDARD.decode(rap).unwrap();
    let nonce_len = env[3] as usize;
    let body_start = 56 + nonce_len;
    let body_len = env.len() - 60 - nonce_len;
    let body = env[body_start..body_start + body_len].to_vec();
    let gzip_len = be32(&env, body_start + body_len);
    let enc_r = &env[36 + nonce_len..36 + nonce_len + 16];
    let (padded, plaintext) = decrypt_payload(enc_r, &body, gzip_len);
    assert_eq!(padded.len(), body_len);
    let xor_key = aes_ecb_decrypt(enc_r, AES_KEY, &SBOX);
    let nonce = env[36..36 + nonce_len].to_vec();
    DecodedRap {
        env,
        xor_key,
        nonce,
        gzip_len,
        body,
        plaintext,
    }
}

#[test]
fn xxhash32_goldens() {
    assert_eq!(xxhash32(b"hello", 0), 4211111929);
    assert_eq!(xxhash32(b"0123456789abcdef0123456789abcdef", 0), 3951594800);
    assert_eq!(xxhash32(&[48], 0), 1212501170);
    assert_eq!(xxhash32(b"", 0), 46947589);
    assert_eq!(xxhash32(b"hello", 123), 2147069998);
}

#[test]
fn aes_enc_block_custom_sbox_golden() {
    let mut pt = [0u8; 16];
    for (i, b) in pt.iter_mut().enumerate() {
        *b = i as u8;
    }
    let out = aes_enc_block(pt, AES_KEY, &SBOX);
    assert_eq!(
        out,
        [
            65, 69, 248, 30, 115, 250, 31, 167, 196, 53, 124, 19, 167, 238, 220, 31
        ]
    );
}

#[test]
fn aes_dec_block_roundtrip() {
    let mut pt = [0u8; 16];
    for (i, b) in pt.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(7).wrapping_add(3);
    }
    let ct = aes_enc_block(pt, AES_KEY, &SBOX);
    assert_eq!(aes_dec_block(ct, AES_KEY, &SBOX), pt);
}

#[test]
fn build_payload_golden() {
    let fp = template_fp();
    assert_eq!(fp.len(), 219);
    let p = build_payload(1735000000000, "/api/sns/web/v1/feed", "", &fp, 48);
    assert_eq!(p.len(), 16 + fp.len());
    assert_eq!(&p[0..2], &[0x03, 0xe8]);
    assert_eq!(&p[10..12], &[0x03, 0xe9]);
    assert_eq!(&p[12..16], &xxhash32(&[48], 0).to_be_bytes());
    assert_eq!(be32(&p, 2), 0x00000193);
    assert_eq!(be32(&p, 6), 0xf60f0600);
    // 与 Node buildPayload 的直接调用结果逐字节一致
    let golden = concat!(
        "03e800000193f60f060003e948454cb233da30303020045c025b025a5a570658595d5442",
        "065233db24e8aa00342b30342c30342d30342e30342f3034103034113034123034133034",
        "1430341530341630341730341830341930341e30341a30341b30341c30341d30347c3030",
        "3030341f30340030340130340630303030340a30303030340c3030303034703030303034",
        "723030303034793030302230303031af516922c231303031af514b075d347430303a3034",
        "76303034c73477303031af516938953475303030303478303473303030343022cfcf34b4",
        "3034b53030303034b03034b13034b23034b330"
    );
    assert_eq!(bytes_to_hex(&p), golden);
}

#[test]
fn build_payload_without_03eb_slot_keeps_fingerprint() {
    let fp = vec![0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07];
    let p = build_payload(1, "/api/x", "body", &fp, 0x30);
    assert_eq!(p.len(), 23);
    assert_eq!(
        &p[16..],
        &fp.iter().map(|b| b ^ 0x30).collect::<Vec<_>>()[..]
    );
}

#[test]
fn encrypt_payload_roundtrip_without_pad() {
    let payload = b"{\"note_id\":\"66aa11bb22cc33dd44ee55ff\",\"source\":\"explore\"}";
    let xor_key = *b"0123456789abcdef";
    let (enc_r, body, gzip_len) = encrypt_payload(payload, &xor_key, 12345, None);
    assert_eq!(enc_r.len(), 16);
    assert_eq!(enc_r, aes_enc_block(xor_key, AES_KEY, &SBOX).to_vec());
    assert_eq!(body.len() % 16, 0);
    assert!(body.len() >= gzip_len as usize + 1);
    assert!(body.len() <= gzip_len as usize + 16);
    let (padded, plain) = decrypt_payload(&enc_r, &body, gzip_len);
    assert_eq!(plain, payload);
    // gzip 头 mtime 字段（小端）写入给定值
    assert_eq!(&padded[0..2], &[0x1f, 0x8b]);
    assert_eq!(
        u32::from_le_bytes([padded[4], padded[5], padded[6], padded[7]]),
        12345
    );
    // 尾部填充必须是 alphabet36 字符
    for &b in &padded[gzip_len as usize..] {
        assert!(ALPHABET36.contains(&b), "pad byte {b} not in alphabet36");
    }
}

#[test]
fn encrypt_payload_with_explicit_pad() {
    let payload = b"{\"k\":1}";
    let xor_key = *b"abcdefghijklmnop";
    let gz = gzip_compress(payload, 0);
    let pad_len = 16 - (gz.len() % 16);
    let pad = vec![b'x'; pad_len];
    let (enc_r, body, gzip_len) = encrypt_payload(payload, &xor_key, 0, Some(&pad));
    assert_eq!(gzip_len as usize, gz.len());
    assert_eq!(body.len(), gz.len() + pad_len);
    let (padded, plain) = decrypt_payload(&enc_r, &body, gzip_len);
    assert_eq!(plain, payload);
    assert_eq!(&padded[gz.len()..], &pad[..]);
}

#[test]
fn build_rap_envelope_roundtrip() {
    let fp = template_fp();
    // 注入字节：b0=0 → mask='0'；xorKey 16 字节 0..15 → "0123456789abcdef"；
    // b1=0 → nonceLen=4；nonce 字节 0,1,2,3 → "0123"。
    let mut bytes = vec![0u8];
    bytes.extend(0u8..16);
    bytes.push(0u8);
    bytes.extend([0u8, 1, 2, 3]);
    let mut rng = RapRng::from_bytes(bytes)
        .with_ts(1735000000000)
        .with_encrypt_time_ms(7);
    let rap = build_rap("/api/sns/web/v1/feed", "", &fp, &mut rng);
    let d = decode_rap(&rap);
    let env = &d.env;
    assert_eq!(&env[0..4], &[0x07, 0x24, 0x01, 4]);
    assert_eq!(be32(env, 4), 1);
    assert_eq!(be32(env, 8), 20);
    assert_eq!(be32(env, 12), d.body.len() as u32 + 4);
    assert_eq!(be32(env, 20), 0x283d);
    assert_eq!(be32(env, 24), 7);
    assert_eq!(&env[28..36], &[0u8; 8]);
    assert_eq!(d.nonce, b"0123");
    assert_eq!(d.xor_key, b"0123456789abcdef");
    assert_eq!(env.len(), 60 + 4 + d.body.len());
    assert_eq!(
        &env[40..56],
        &aes_enc_block(*b"0123456789abcdef", AES_KEY, &SBOX)
    );
    assert_eq!(be32(env, 56), 16);
    assert_eq!(be32(env, 60 + d.body.len()), d.gzip_len);
    assert_eq!(be32(env, 16), xxhash32(&env[36..], 0));
    let expected_plain = build_payload(
        1735000000000,
        "//edith.xiaohongshu.com/api/sns/web/v1/feed",
        "",
        &fp,
        48,
    );
    assert_eq!(d.plaintext, expected_plain);
    // RequestHash 槽位（0x03eb 后 4 字节，位于指纹偏移 24）写入 xxhash32(url+data)，再整体 XOR mask
    let url = "//edith.xiaohongshu.com/api/sns/web/v1/feed";
    let req_hash = xxhash32(url.as_bytes(), 0).to_be_bytes();
    let masked: Vec<u8> = req_hash.iter().map(|b| b ^ 48).collect();
    assert_eq!(&d.plaintext[16 + 24..16 + 28], &masked[..]);
}

#[test]
fn build_rap_nonce_length_buckets() {
    let fp = template_fp();
    for (b1, expected_len) in [
        (0u8, 4usize),
        (85, 4),
        (86, 5),
        (171, 5),
        (172, 6),
        (255, 6),
    ] {
        let mut bytes = vec![0u8];
        bytes.extend(0u8..16);
        bytes.push(b1);
        bytes.extend(std::iter::repeat_n(7u8, 6));
        let mut rng = RapRng::from_bytes(bytes)
            .with_ts(1735000000000)
            .with_encrypt_time_ms(1);
        let rap = build_rap("/api/sns/web/v1/feed", "", &fp, &mut rng);
        let d = decode_rap(&rap);
        assert_eq!(d.nonce.len(), expected_len, "b1={b1}");
        assert_eq!(d.env[3] as usize, expected_len);
        assert_eq!(d.env.len(), 60 + expected_len + d.body.len());
        assert!(d.nonce.iter().all(|b| ALPHABET36.contains(b)));
    }
}

#[test]
fn build_rap_url_rule() {
    let fp = template_fp();
    for (api, data, expected_url) in [
        (
            "https://www.xiaohongshu.com/api/x",
            "{\"a\":1}",
            "https://www.xiaohongshu.com/api/x",
        ),
        ("//host.example/api/y", "", "//host.example/api/y"),
        (
            "/api/sns/web/v1/feed",
            "{}",
            "//edith.xiaohongshu.com/api/sns/web/v1/feed",
        ),
    ] {
        let mut bytes = vec![0u8];
        bytes.extend(0u8..16);
        bytes.push(0u8);
        bytes.extend([0u8, 1, 2, 3]);
        let mut rng = RapRng::from_bytes(bytes)
            .with_ts(1735000000000)
            .with_encrypt_time_ms(1);
        let rap = build_rap(api, data, &fp, &mut rng);
        let d = decode_rap(&rap);
        let expected = build_payload(1735000000000, expected_url, data, &fp, 48);
        assert_eq!(d.plaintext, expected, "api={api}");
    }
}

#[test]
fn build_rap_default_rng_roundtrip() {
    let fp = template_fp();
    let mut rng = RapRng::new();
    let rap = build_rap(
        "/api/sns/web/v1/feed",
        "{\"note_id\":\"abc\"}",
        &fp,
        &mut rng,
    );
    let d = decode_rap(&rap);
    assert!(d.nonce.len() >= 4 && d.nonce.len() <= 6);
    assert!(d.nonce.iter().all(|b| ALPHABET36.contains(b)));
    assert!(d.xor_key.iter().all(|b| ALPHABET36.contains(b)));
    assert_eq!(be32(&d.env, 16), xxhash32(&d.env[36..], 0));
    // 指纹首字节为 0x03（0x03ea 操作码），故 mask = plaintext[16] ^ 0x03
    let mask = d.plaintext[16] ^ 0x03;
    assert!(ALPHABET36.contains(&mask), "mask {mask} not in alphabet36");
    let expected = build_payload(
        u64::from_be_bytes([
            d.plaintext[2],
            d.plaintext[3],
            d.plaintext[4],
            d.plaintext[5],
            d.plaintext[6],
            d.plaintext[7],
            d.plaintext[8],
            d.plaintext[9],
        ]),
        "//edith.xiaohongshu.com/api/sns/web/v1/feed",
        "{\"note_id\":\"abc\"}",
        &fp,
        mask,
    );
    assert_eq!(d.plaintext, expected);
}
