use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use indexmap::IndexMap;
use serde_json::Value;
use xhs_search_rs::crypto::des::encrypt_ecb_zero_padding;
use xhs_search_rs::crypto::ssk::{SERVER_PUBLIC_KEY, accept_ssk, create_handshake};
use xhs_search_rs::profile::{
    ProfileOptions, build_profile_fields, generate_profile_data, profile_data_options,
};
use xhs_search_rs::session::build_session;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/profile_golden.json")).unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn opts_from_fixture(v: &Value) -> ProfileOptions {
    let o = &v["options"];
    let mut fields = IndexMap::new();
    if let Some(f) = o.get("fields").and_then(|x| x.as_object()) {
        for (k, val) in f {
            fields.insert(k.clone(), val.clone());
        }
    }
    ProfileOptions {
        fields,
        timestamp_ms: o["timestampMs"].as_u64().unwrap(),
        ets: o["ets"].as_u64().unwrap(),
        document_cookie: o
            .get("documentCookie")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        time_origin: o["timeOrigin"].as_f64().unwrap(),
        i12_seed: o.get("i12Seed").and_then(|x| x.as_u64()).map(|x| x as u8),
        telemetry_fi: o.get("telemetryFi").and_then(|x| x.as_u64()).map(|x| x as u32),
    }
}

#[test]
fn server_public_key_constant_matches_js() {
    assert_eq!(SERVER_PUBLIC_KEY, "Kr0iygsCu3inYJNXCL4k4JuzaYQ2afI1xbwc7BH6sm8=");
    assert_eq!(B64.decode(SERVER_PUBLIC_KEY).unwrap().len(), 32);
}

#[test]
fn create_handshake_outputs_two_distinct_32_byte_keys() {
    let (private, public) = create_handshake();
    let priv_raw = B64.decode(&private).unwrap();
    let pub_raw = B64.decode(&public).unwrap();
    assert_eq!(priv_raw.len(), 32);
    assert_eq!(pub_raw.len(), 32);
    assert_ne!(private, public);
    let (private2, public2) = create_handshake();
    assert_ne!(private, private2);
    assert_ne!(public, public2);
}

#[test]
fn accept_ssk_matches_node_golden() {
    let g = fixture();
    let s = &g["ssk"];
    let out = accept_ssk(
        s["client_private_key_base64"].as_str().unwrap(),
        s["encrypted_ssk_base64"].as_str().unwrap(),
        s["server_public_key_base64"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(out, s["ssk_base64"].as_str().unwrap());
    assert_eq!(out, s["plain_base64"].as_str().unwrap());
}

#[test]
fn accept_ssk_rejects_bad_inputs() {
    let g = fixture();
    let s = &g["ssk"];
    let private = s["client_private_key_base64"].as_str().unwrap();
    let server = s["server_public_key_base64"].as_str().unwrap();

    let err = accept_ssk(
        private,
        s["truncated_ssk_base64"].as_str().unwrap(),
        server,
    )
    .unwrap_err();
    assert!(err.contains("encrypted SSK is truncated"), "{err}");

    let err = accept_ssk(
        private,
        s["short_encrypted_ssk_base64"].as_str().unwrap(),
        server,
    )
    .unwrap_err();
    assert!(err.contains("decrypted SSK is too short"), "{err}");

    let err = accept_ssk("not-base64!!!", s["encrypted_ssk_base64"].as_str().unwrap(), server)
        .unwrap_err();
    assert!(err.contains("private key"), "{err}");

    let err = accept_ssk("AAAA", s["encrypted_ssk_base64"].as_str().unwrap(), server).unwrap_err();
    assert!(err.contains("private key"), "{err}");

    let err = accept_ssk(private, "@@@@", server).unwrap_err();
    assert!(err.contains("encrypted SSK"), "{err}");

    let err = accept_ssk(private, s["encrypted_ssk_base64"].as_str().unwrap(), "AAAA").unwrap_err();
    assert!(err.contains("public key"), "{err}");
}

#[test]
fn des_ecb_zero_padding_standard_vector() {
    let key = [0x13, 0x34, 0x57, 0x79, 0x9b, 0xbc, 0xdf, 0xf1];
    let plain = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
    let out = encrypt_ecb_zero_padding(&plain, &key);
    assert_eq!(hex(&out), "85e813540f0ab405");

    // 长度已是 8 的倍数时不追加整块零（CryptoJS ZeroPadding 语义）。
    let full = encrypt_ecb_zero_padding(&[0u8; 8], &key);
    assert_eq!(full.len(), 8);
    // 非倍数补零到下一个 8 字节块。
    let partial = encrypt_ecb_zero_padding(b"abc", &key);
    assert_eq!(partial.len(), 8);
    let mut padded = [0u8; 8];
    padded[..3].copy_from_slice(b"abc");
    assert_eq!(partial, encrypt_ecb_zero_padding(&padded, &key));
}

#[test]
fn generate_profile_data_matches_node_golden() {
    let g = fixture();
    let cases = g["profile"].as_object().unwrap();
    assert!(cases.len() >= 4);
    for (name, case) in cases {
        let opts = opts_from_fixture(case);
        let out = generate_profile_data(&opts).unwrap();
        assert_eq!(out, case["profileData"].as_str().unwrap(), "case {name}");
        assert_eq!(out.len(), case["length"].as_u64().unwrap() as usize, "case {name} len");
        assert!(out.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }
    let fixed = opts_from_fixture(&g["profile"]["fixed"]);
    let out = generate_profile_data(&fixed).unwrap();
    assert_eq!(out.len(), 10320);
}

#[test]
fn build_profile_fields_preserves_order_and_semantics() {
    let g = fixture();
    let fixed = opts_from_fixture(&g["profile"]["fixed"]);
    let fields = build_profile_fields(&fixed).unwrap();
    assert_eq!(fields.len(), 82);
    let keys: Vec<&str> = fields.keys().map(|k| k.as_str()).collect();
    assert_eq!(keys[0], "x1");
    assert_eq!(keys[keys.len() - 1], "x84");
    assert_eq!(fields["x44"], Value::String("1735000000000".into()));
    assert_eq!(fields["x57"], Value::String("a1=abc".into()));
    assert!(fields["x1"].as_str().unwrap().contains("Chrome/152.0.0.0"));

    let old = opts_from_fixture(&g["profile"]["webBuild632"]);
    let old_fields = build_profile_fields(&old).unwrap();
    assert!(old_fields["x1"].as_str().unwrap().contains("Chrome/150.0.0.0"));
    assert_eq!(old_fields["x57"], Value::String("a1=abc; webBuild=6.32.2".into()));

    let no_cookie = opts_from_fixture(&g["profile"]["noDocumentCookie"]);
    let no_cookie_fields = build_profile_fields(&no_cookie).unwrap();
    assert_eq!(
        no_cookie_fields["x57"],
        Value::String("ets=1735000000000; domain=.xiaohongshu.com; path=/; max-age=2592000".into())
    );
    // x84 模板把 __TIME_ORIGIN__ 替换为 time_origin 的 JS 数字字符串。
    let x84 = no_cookie_fields["x84"].as_str().unwrap();
    assert!(x84.contains("mt:{to:1734999999000}"), "{x84}");
}

#[test]
fn build_profile_fields_rejects_unknown_override() {
    let g = fixture();
    let mut opts = opts_from_fixture(&g["profile"]["fixed"]);
    opts.fields.insert("nope".into(), Value::String("x".into()));
    let err = build_profile_fields(&opts).unwrap_err();
    assert_eq!(err, "unsupported webProfile field: nope");
    let err = generate_profile_data(&opts).unwrap_err();
    assert_eq!(err, "unsupported webProfile field: nope");
}

#[test]
fn build_profile_fields_override_keeps_position() {
    let g = fixture();
    let mut opts = opts_from_fixture(&g["profile"]["fixed"]);
    opts.fields.insert("x44".into(), Value::String("12345".into()));
    let fields = build_profile_fields(&opts).unwrap();
    assert_eq!(fields["x44"], Value::String("12345".into()));
    let keys: Vec<&str> = fields.keys().map(|k| k.as_str()).collect();
    let pos = keys.iter().position(|k| *k == "x44").unwrap();
    assert_eq!(keys[pos + 1], "x45");
    assert_eq!(fields.len(), 82);
}

#[test]
fn build_profile_fields_validates_integer_ranges() {
    let g = fixture();
    let mut opts = opts_from_fixture(&g["profile"]["fixed"]);
    opts.telemetry_fi = Some(1_000_001);
    let err = build_profile_fields(&opts).unwrap_err();
    assert_eq!(err, "integer option must be in [0, 1000000]");
    opts.telemetry_fi = None;
    opts.timestamp_ms = 0;
    let err = build_profile_fields(&opts).unwrap_err();
    assert!(err.contains("integer option must be in"), "{err}");
}

fn temp_home(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("xhs-rs-ssk-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    dir
}

#[test]
fn profile_data_options_from_session() {
    let dir = temp_home("opts");
    std::fs::write(
        dir.join("bin").join("cookies.json"),
        r#"{"cookies":[{"name":"a1","value":"x"},{"name":"webBuild","value":"6.47.2"},{"name":"loadts","value":"1735000000100"},{"name":"ets","value":"1735000000123"},{"name":"web_session","value":"s1"},{"name":"acw_tc","value":"edge"}]}"#,
    )
    .unwrap();
    let env = dir.to_str().unwrap().to_string();
    let s = build_session(Some(&env)).unwrap();
    let opts = profile_data_options(&s);
    assert_eq!(opts.ets, 1735000000123);
    assert_eq!(opts.document_cookie.as_deref(), Some("a1=x; webBuild=6.47.2; loadts=1735000000100; ets=1735000000123"));
    assert_eq!(opts.time_origin, 1735000000100.0 - 791.9);
    assert!(opts.fields.is_empty());
    assert_eq!(opts.i12_seed, None);
    assert_eq!(opts.telemetry_fi, None);
    assert!(opts.timestamp_ms > 0);
    let data = generate_profile_data(&opts).unwrap();
    assert!(data.len() >= 10000 && data.len() <= 20000, "len {}", data.len());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn profile_data_options_ets_fallback_normalizes_loadts() {
    let dir = temp_home("ets");
    std::fs::write(
        dir.join("bin").join("cookies.json"),
        r#"{"cookies":[{"name":"a1","value":"x"},{"name":"loadts","value":"1735000000101"}]}"#,
    )
    .unwrap();
    let env = dir.to_str().unwrap().to_string();
    let s = build_session(Some(&env)).unwrap();
    let opts = profile_data_options(&s);
    assert_eq!(opts.ets, 1735000000102);
    assert_eq!(opts.time_origin, 1735000000101.0 - 791.9);
    let _ = std::fs::remove_dir_all(&dir);
}
