use xhs_search_rs::sign::mns::{
    PackInput, base58_custom, base64_custom, dsf, env_fp, pack_plaintext, sign_mns0101,
    sign_mns0201, sign_mns0301,
};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

fn golden() -> serde_json::Value {
    serde_json::from_str(include_str!("fixtures/sign_golden.json")).unwrap()
}

#[test]
fn dsf_matches_js() {
    // 计划文档样例写的是 04281481e827cd362edb3ebed5ceec89，但本地 mns.js
    // （xhs_core/js/mns.js:107）实测 dsf([1,2,3]) 输出如下，fixture 同源生成。
    let g = golden();
    assert_eq!(hex(&dsf(&[1, 2, 3])), g["dsf123_hex"].as_str().unwrap());
    assert_eq!(hex(&dsf(&[1, 2, 3])), "04e4978ae827cd362edd3bbed5ceec89");
    assert_eq!(hex(&dsf(&[])), "0ae49784803fad4e3add3bb2d5ce8c89");
    assert_eq!(
        hex(&dsf(&[1, 2, 3, 4, 5, 6, 7, 8])),
        "dd0ea85763aac2e4ed38bafd367ab4de"
    );
    assert_eq!(
        hex(&dsf(&[1, 2, 3, 4, 5, 6, 7, 8, 9])),
        "0cd0d854b2873ce24cb91af8275a85de"
    );
}

#[test]
fn sign_matches_golden() {
    let g = golden();
    let p = golden_input();
    assert_eq!(hex(&pack_plaintext(&p).unwrap()), g["pack_hex"].as_str().unwrap());
    assert_eq!(sign_mns0301(&p).unwrap(), g["sign0301"].as_str().unwrap());
    assert_eq!(
        sign_mns0301(&p).unwrap(),
        "mns0301_gRaKqMGsr9l5ymvhot0idENGtT2zR85V1/jxYGkI2j5z7I4dyr3yYsvBMY7SypUNujs67OiE5qHZR3ZdTj572ZgNqyNhN+8gdzzr48Cxz0eoLV7NF13GguC+GyQ6LEapswyJs3ygD2Qg9k91gI3lr3He3+oeb1EfWUxFsOz6J2rml+J2qS7/k53JOwLD39=="
    );
}

#[test]
fn sign_has_mns0301_prefix() {
    let s = sign_mns0301(&golden_input()).unwrap();
    assert!(s.starts_with("mns0301_") && s.len() > 150);
}

#[test]
fn pack_plaintext_rejects_oversized_fields() {
    let mut p = golden_input();
    p.a1 = "a".repeat(256);
    let err = pack_plaintext(&p).unwrap_err();
    assert!(err.contains("a1 too long"), "{err}");
    assert!(sign_mns0301(&p).unwrap_err().contains("a1 too long"));
    assert!(sign_mns0101(&p).unwrap_err().contains("a1 too long"));
    assert!(sign_mns0201(&p).unwrap_err().contains("a1 too long"));

    let mut p = golden_input();
    p.app_id = "x".repeat(256);
    assert!(pack_plaintext(&p).unwrap_err().contains("appId too long"));

    let mut p = golden_input();
    p.device_tag = "y".repeat(256);
    assert!(pack_plaintext(&p).unwrap_err().contains("deviceTag too long"));
}

#[test]
fn env_fp_layout() {
    let tail = [249, 65, 103, 103, 201, 181, 129, 99, 94, 7, 79, 74, 132, 21];
    let fp = env_fp(0x78, &tail);
    assert_eq!(fp.len(), 16);
    assert_eq!(fp[0], 1);
    assert_eq!(fp[1], 0x78 ^ 115);
    assert_eq!(&fp[2..], &tail);
}

#[test]
fn base64_custom_matches_js() {
    assert_eq!(base64_custom(&[]), "");
    assert_eq!(base64_custom(&[1, 2, 3]), "Mvyq");
    assert_eq!(base64_custom(&[0]), "MM==");
    assert_eq!(base64_custom(&[0, 0, 1]), "MMMf");
    assert_eq!(base64_custom(&[255, 254, 253, 252]), "GGk6GM==");
    assert_eq!(
        base64_custom(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
        "MvyqfMnbf9FzgFZR"
    );
}

#[test]
fn base58_custom_matches_js() {
    assert_eq!(base58_custom(&[]), "");
    assert_eq!(base58_custom(&[0]), "1");
    assert_eq!(base58_custom(&[1, 2, 3]), "zjB");
    assert_eq!(base58_custom(&[0, 0, 1]), "11O");
    assert_eq!(base58_custom(&[255, 254, 253, 252]), "tedLMT");
    assert_eq!(
        base58_custom(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
        "OS+mYXTpX7OwCGwt"
    );
}

#[test]
fn pack_nop_device_tag_uses_md5_api() {
    let mut p = golden_input();
    p.device_tag = "nop".into();
    assert_eq!(
        hex(&pack_plaintext(&p).unwrap()),
        "7968602978563412c8060ff69301000064060ff6930100000100000048050000530000009633a8ca543e84b83231393132333435363738616263646566303132333435363738396162636465663031323334353637383961626364656630310a7868732d70632d776562010bf9416767c9b581635e074f4a8415036e6f7010910d0ff2f935e7cf7dc732d4bb9aab93"
    );
}

#[test]
fn pack_empty_fields_matches_js() {
    let p = PackInput {
        api: "/api/sns/web/v1/feed".into(),
        data: String::new(),
        full_len: 0,
        a1: String::new(),
        app_id: String::new(),
        device_tag: String::new(),
        version: 0,
        ts: 0,
        loadts: 0,
        seq: 0,
        env_const: 0,
        env_fp_tail: [0; 14],
    };
    assert_eq!(
        hex(&pack_plaintext(&p).unwrap()),
        "796860290000000000000000000000000000000000000000000000000000000014000000e975778a814d9fb7000a7868732d70632d7765620173000000000000000000000000000002613310c8cc4a260a5e667a1fdf40f98200a3b4"
    );
}

#[test]
fn pack_full_len_and_utf8_matches_js() {
    let p = PackInput {
        api: "/api/a".into(),
        data: "x".into(),
        full_len: 7,
        a1: "中文a1".into(),
        app_id: "app".into(),
        device_tag: "nop".into(),
        version: 256,
        ts: 1,
        loadts: 2,
        seq: 3,
        env_const: 4,
        env_fp_tail: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14],
    };
    assert_eq!(
        hex(&pack_plaintext(&p).unwrap()),
        "796860290001000001000000000000000200000000000000030000000400000007000000b7060f998337cb3d04e4b8ade6968761310361707001730102030405060708090a0b0c0d0e036e6f7010d8aa5e0a2f24310872e8e144fd376f2b"
    );
}

fn golden_input() -> PackInput {
    PackInput {
        api: "/api/sns/web/v1/feed".into(),
        data: r#"{"source_note_id":"66aa11bb22cc33dd44ee55ff","备注":"测试"}"#.into(),
        full_len: 0,
        a1: "1912345678abcdef0123456789abcdef0123456789abcdef01".into(),
        app_id: "xhs-pc-web".into(),
        device_tag: "a3".into(),
        version: 305419896,
        ts: 1735000000200,
        loadts: 1735000000100,
        seq: 1,
        env_const: 1352,
        env_fp_tail: [249, 65, 103, 103, 201, 181, 129, 99, 94, 7, 79, 74, 132, 21],
    }
}
