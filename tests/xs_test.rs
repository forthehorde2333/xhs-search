use serde_json::Value;
use xhs_search_rs::sign::mns::{PackInput, sign_mns0301};
use xhs_search_rs::sign::xs::{ALPHABET_XS, XsOptions, custom_b64_xs, encode_xs, x4_label};
use xhs_search_rs::sign::xs_common::{XsCommonOptions, gens9, xs_common};

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/sign_golden.json")).unwrap()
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

fn b64_xs_decode(s: &str) -> Vec<u8> {
    let mut rev = [0u8; 256];
    for (i, &c) in ALPHABET_XS.iter().enumerate() {
        rev[c as usize] = i as u8;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    for chunk in bytes.chunks(4) {
        let a = rev[chunk[0] as usize] as u32;
        let b = rev[chunk[1] as usize] as u32;
        let c = if chunk[2] == b'=' {
            0
        } else {
            rev[chunk[2] as usize] as u32
        };
        let d = if chunk[3] == b'=' {
            0
        } else {
            rev[chunk[3] as usize] as u32
        };
        out.push(((a << 2) | (b >> 4)) as u8);
        if chunk[2] != b'=' {
            out.push((((b & 0x0f) << 4) | (c >> 2)) as u8);
        }
        if chunk[3] != b'=' {
            out.push((((c & 0x03) << 6) | d) as u8);
        }
    }
    out
}

#[test]
fn sign_full_golden_parity() {
    let g = golden();
    let sf = &g["signFull"];
    let p = golden_input();
    let x3 = sign_mns0301(&p).unwrap();
    assert_eq!(x3, g["sign0301"].as_str().unwrap());
    assert_eq!(x3, sf["x3"].as_str().unwrap());
    // x5 = md5(api + data) 的十六进制串
    let md5_hex = "ee4bd0b22c46fcc08c44136e2c125969";
    let xs = encode_xs(
        &x3,
        "string",
        &XsOptions {
            x5: Some(md5_hex.into()),
            ..Default::default()
        },
    );
    assert_eq!(xs, sf["xs"].as_str().unwrap());
    let xt = sf["xt"].as_str().unwrap();
    assert_eq!(xt, "1735000000300");
    let common = xs_common(
        &p.a1,
        xt,
        &xs,
        "1735000000100;abc",
        "B1TESTVALUE",
        &XsCommonOptions {
            web_build: Some("6.47.2".into()),
            ..Default::default()
        },
    );
    assert_eq!(common, sf["xs_common"].as_str().unwrap());
    let raw = String::from_utf8(b64_xs_decode(&xs[4..])).unwrap();
    assert!(raw.starts_with(
        "{\"x0\":\"4.4.3\",\"x1\":\"xhs-pc-web\",\"x2\":\"Windows\",\"x3\":\"mns0301_"
    ));
    assert!(raw.ends_with("\",\"x4\":\"string\",\"x5\":\"ee4bd0b22c46fcc08c44136e2c125969\"}"));
    assert!(!raw.contains("\"x6\""));
    assert!(!raw.contains("\"x7\""));
}

#[test]
fn xs_common_cold_and_warm_golden() {
    let g = golden();
    let sf = &g["signFull"];
    let a1 = "1912345678abcdef0123456789abcdef0123456789abcdef01";
    let xt = sf["xt"].as_str().unwrap();
    let xs = sf["xs"].as_str().unwrap();
    let opts = XsCommonOptions {
        web_build: Some("6.47.2".into()),
        ..Default::default()
    };
    let cold = xs_common(a1, xt, xs, "1735000000100;abc", "", &opts);
    assert_eq!(cold, g["xsCommonCold"].as_str().unwrap());
    let cold_raw = String::from_utf8(b64_xs_decode(&cold)).unwrap();
    assert_eq!(
        cold_raw,
        "{\"s0\":5,\"s1\":\"\",\"x0\":\"1\",\"x1\":\"4.4.3\",\"x2\":\"Windows\",\"x3\":\"xhs-pc-web\",\"x4\":\"6.47.2\",\"x5\":\"1912345678abcdef0123456789abcdef0123456789abcdef01\",\"x6\":\"\",\"x7\":\"\",\"x8\":null,\"x9\":-931954833,\"x10\":0,\"x11\":\"normal\",\"x12\":\"1735000000100;abc\"}"
    );
    let cold_v: Value = serde_json::from_str(&cold_raw).unwrap();
    assert!(cold_v["x8"].is_null());
    assert_eq!(cold_v["x9"].to_string(), gens9("null"));
    assert_eq!(cold_v["x10"].as_i64().unwrap(), 0);

    let warm = xs_common(a1, xt, xs, "1735000000100;abc", "B1TESTVALUE", &opts);
    assert_eq!(warm, sf["xs_common"].as_str().unwrap());
    let warm_raw = String::from_utf8(b64_xs_decode(&warm)).unwrap();
    let warm_v: Value = serde_json::from_str(&warm_raw).unwrap();
    assert_eq!(warm_v["x8"].as_str().unwrap(), "B1TESTVALUE");
    assert_eq!(warm_v["x9"].to_string(), gens9("B1TESTVALUE"));
    assert_eq!(warm_v["x9"].as_i64().unwrap(), 1758098245);
    assert_eq!(warm_v["x10"].as_i64().unwrap(), 0);
}

#[test]
fn gens9_matches_js() {
    let g = golden();
    assert_eq!(gens9("null"), "-931954833");
    assert_eq!(gens9("null"), g["gens9Null"].to_string());
    assert_eq!(gens9(""), "-306674912");
    assert_eq!(gens9("a"), "84884835");
    assert_eq!(gens9("abc"), "-660815134");
    assert_eq!(gens9("B1TESTVALUE"), "1758098245");
}

#[test]
fn custom_b64_xs_matches_js() {
    assert_eq!(custom_b64_xs(&[]), "");
    assert_eq!(custom_b64_xs(&[1, 2, 3]), "ZcHe");
    assert_eq!(custom_b64_xs(&[0]), "ZZ==");
    assert_eq!(custom_b64_xs(&[255, 254]), "55h=");
}

#[test]
fn x4_label_matches_sign_js_typeof_rule() {
    assert_eq!(x4_label(""), "");
    assert_eq!(x4_label(r#"{"a":1}"#), "object");
    assert_eq!(x4_label(r#"[1,2]"#), "object");
    assert_eq!(x4_label("plain"), "string");
    assert_eq!(x4_label("123"), "string");
    assert_eq!(x4_label("null"), "string");
}

#[test]
fn encode_xs_optional_fields_match_js() {
    let g = golden();
    let with_ssk = encode_xs(
        "X3",
        "string",
        &XsOptions {
            x5: Some("abc".into()),
            x6: Some(serde_json::json!({"xhs-pc-web": "sig"})),
            x7: Some(serde_json::json!({"xhs-pc-web": "ssk"})),
            ..Default::default()
        },
    );
    assert_eq!(with_ssk, g["encodeXsWithSsk"].as_str().unwrap());
    let no_opt = encode_xs("X3", "", &XsOptions::default());
    assert_eq!(no_opt, g["encodeXsNoOpt"].as_str().unwrap());
    let raw = String::from_utf8(b64_xs_decode(&no_opt[4..])).unwrap();
    assert_eq!(
        raw,
        "{\"x0\":\"4.4.3\",\"x1\":\"xhs-pc-web\",\"x2\":\"Windows\",\"x3\":\"X3\",\"x4\":\"\"}"
    );
}

#[test]
fn xs_common_options_and_sign_count() {
    let s = xs_common("a1v", "xt", "xs", "dsl", "b1v", &XsCommonOptions::default());
    let v: Value = serde_json::from_slice(&b64_xs_decode(&s)).unwrap();
    assert_eq!(v["s0"], 5);
    assert_eq!(v["s1"], "");
    assert_eq!(v["x0"], "1");
    assert_eq!(v["x1"], "4.4.3");
    assert_eq!(v["x2"], "Windows");
    assert_eq!(v["x3"], "xhs-pc-web");
    assert_eq!(v["x4"], "6.47.2");
    assert_eq!(v["x5"], "a1v");
    assert_eq!(v["x6"], "");
    assert_eq!(v["x7"], "");
    assert_eq!(v["x8"], "b1v");
    assert_eq!(v["x10"], 0);
    assert_eq!(v["x11"], "normal");
    assert_eq!(v["x12"], "dsl");
    let opts = XsCommonOptions {
        b1b1: Some("2".into()),
        sign_version: Some("4.3.7".into()),
        platform: Some("macOS".into()),
        app_id: Some("other".into()),
        web_build: Some("6.32.2".into()),
        sign_count: Some(7),
    };
    let s2 = xs_common("a1v", "xt", "xs", "dsl", "b1v", &opts);
    let v2: Value = serde_json::from_slice(&b64_xs_decode(&s2)).unwrap();
    assert_eq!(v2["x0"], "2");
    assert_eq!(v2["x1"], "4.3.7");
    assert_eq!(v2["x2"], "macOS");
    assert_eq!(v2["x3"], "other");
    assert_eq!(v2["x4"], "6.32.2");
    assert_eq!(v2["x10"], 7);
}
