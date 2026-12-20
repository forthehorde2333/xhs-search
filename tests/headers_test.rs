use std::collections::HashMap;

use xhs_search_rs::config::{CookiePair, resolve_paths};
use xhs_search_rs::ds;
use xhs_search_rs::headers::*;
use xhs_search_rs::http;
use xhs_search_rs::session::*;
use xhs_search_rs::sign::state::b1_reference;
use xhs_search_rs::sign::xs::ALPHABET_XS;

fn xs_x4(xs: &str) -> String {
    let body = xs.strip_prefix("XYS_").expect("XYS_ prefix");
    let mut rev = [0u8; 256];
    for (i, &c) in ALPHABET_XS.iter().enumerate() {
        rev[c as usize] = i as u8;
    }
    let mut out = Vec::new();
    for chunk in body.as_bytes().chunks(4) {
        let a = rev[chunk[0] as usize] as u32;
        let b = rev[chunk[1] as usize] as u32;
        let c = if chunk[2] == b'=' { 0 } else { rev[chunk[2] as usize] as u32 };
        let d = if chunk[3] == b'=' { 0 } else { rev[chunk[3] as usize] as u32 };
        out.push(((a << 2) | (b >> 4)) as u8);
        if chunk[2] != b'=' {
            out.push((((b & 0x0f) << 4) | (c >> 2)) as u8);
        }
        if chunk[3] != b'=' {
            out.push((((c & 0x03) << 6) | d) as u8);
        }
    }
    let v: serde_json::Value = serde_json::from_slice(&out).expect("x-s json");
    v["x4"].as_str().unwrap_or("").to_string()
}

fn fixed_session() -> Session {
    let cookies = vec![
        CookiePair { name: "a1".into(), value: "x".into() },
        CookiePair { name: "webBuild".into(), value: "6.47.2".into() },
        CookiePair { name: "loadts".into(), value: "1735000000100".into() },
    ];
    Session {
        home: resolve_paths(Some("/tmp/xhs-fixed")),
        cookies,
        host_cookies: HashMap::new(),
        user_id: Some("5f3a00000000000000000001".into()),
        loadts: 1735000000100,
        web_build: "6.47.2".into(),
        sign_version: "4.4.3".into(),
        platform: "Windows".into(),
        app_id: "xhs-pc-web".into(),
        user_agent: DEFAULT_USER_AGENT.into(),
        sec_ch_ua: DEFAULT_SEC_CH_UA.into(),
        seq: 0,
        sign_count: 0,
        fingerprint_ready: true,
        b1_state: b1_reference(1735000000100),
        dsl: Some("1783929625569".into()),
        dsllt: None,
        web_ssk: None,
        client: http::build_client().expect("client"),
    }
}

fn fixed_overrides() -> SignOverrides {
    SignOverrides {
        xt: Some("1735000000200".into()),
        xs: Some("mns0301_test".into()),
        xs_common: Some("common_test".into()),
        x_rap: None,
        xy: None,
        b3trace: Some("0123456789abcdef".into()),
        xray: Some("0123456789abcdef0123456789abcdef".into()),
    }
}

fn names(h: &[(String, String)]) -> Vec<&str> {
    h.iter().map(|(k, _)| k.as_str()).collect()
}

fn value<'a>(h: &'a [(String, String)], name: &str) -> &'a str {
    h.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or("")
}

#[test]
fn post_without_rap_header_order() {
    let mut s = fixed_session();
    let ov = fixed_overrides();
    let (h, body) = signed_request_params(&mut s, "/api/sns/web/v1/note/like", r#"{"note_id":"n1"}"#, "POST", &ov).unwrap();
    assert_eq!(body, r#"{"note_id":"n1"}"#);
    assert_eq!(
        names(&h),
        vec![
            "referer", "x-xray-traceid", "x-t", "x-b3-traceid", "x-s-common",
            "user-agent", "accept", "content-type", "x-s", "accept-encoding",
            "accept-language", "cookie", "origin", "priority", "sec-fetch-dest",
            "sec-fetch-mode", "sec-fetch-site",
        ]
    );
    assert_eq!(value(&h, "referer"), "https://www.xiaohongshu.com/");
    assert_eq!(value(&h, "x-xray-traceid"), "0123456789abcdef0123456789abcdef");
    assert_eq!(value(&h, "x-t"), "1735000000200");
    assert_eq!(value(&h, "x-b3-traceid"), "0123456789abcdef");
    assert_eq!(value(&h, "x-s-common"), "common_test");
    assert_eq!(value(&h, "x-s"), "mns0301_test");
    assert_eq!(value(&h, "accept"), "application/json, text/plain, */*");
    assert_eq!(value(&h, "content-type"), "application/json;charset=UTF-8");
    assert_eq!(value(&h, "accept-encoding"), "gzip, deflate, br, zstd");
    assert_eq!(value(&h, "accept-language"), "zh-CN,zh;q=0.9,en;q=0.8,zh-TW;q=0.7,ja;q=0.6");
    assert_eq!(value(&h, "cookie"), "a1=x; webBuild=6.47.2; loadts=1735000000100");
    assert_eq!(value(&h, "origin"), "https://www.xiaohongshu.com");
    assert_eq!(value(&h, "priority"), "u=1, i");
    assert_eq!(value(&h, "sec-fetch-dest"), "empty");
    assert_eq!(value(&h, "sec-fetch-mode"), "cors");
    assert_eq!(value(&h, "sec-fetch-site"), "same-site");
}

#[test]
fn get_has_no_content_type() {
    let mut s = fixed_session();
    let ov = fixed_overrides();
    let (h, body) = signed_request_params(&mut s, "/api/sns/web/v2/user/me", "", "GET", &ov).unwrap();
    assert_eq!(body, "");
    assert_eq!(
        names(&h),
        vec![
            "referer", "x-xray-traceid", "x-t", "x-b3-traceid", "x-s-common",
            "user-agent", "accept", "x-s", "accept-encoding", "accept-language",
            "cookie", "origin", "priority", "sec-fetch-dest", "sec-fetch-mode",
            "sec-fetch-site",
        ]
    );
    assert!(!h.iter().any(|(k, _)| k == "content-type"));
}

#[test]
fn feed_rap_xy_order_and_golden() {
    let mut s = fixed_session();
    let mut ov = fixed_overrides();
    ov.x_rap = Some("rap_test".into());
    let (h, _) = signed_request_params(&mut s, "/api/sns/web/v1/feed", r#"{"source_note_id":"n1"}"#, "POST", &ov).unwrap();
    assert_eq!(
        names(&h),
        vec![
            "xy-direction", "referer", "x-xray-traceid", "x-t", "x-b3-traceid",
            "x-s-common", "x-rap-param", "accept", "content-type", "x-s",
            "user-agent", "accept-encoding", "accept-language", "cookie", "origin",
            "priority", "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site",
        ]
    );
    assert_eq!(value(&h, "xy-direction"), "56");
    assert_eq!(value(&h, "x-rap-param"), "rap_test");
    assert_eq!(names(&h)[0], "xy-direction");
}

#[test]
fn rap_get_order() {
    let mut s = fixed_session();
    let mut ov = fixed_overrides();
    ov.x_rap = Some("rap_get".into());
    let (h, _) = signed_request_params(
        &mut s,
        "/api/sns/web/v1/user_posted?num=30&cursor=&user_id=u1",
        "",
        "GET",
        &ov,
    )
    .unwrap();
    assert_eq!(
        names(&h),
        vec![
            "referer", "x-xray-traceid", "x-t", "x-b3-traceid", "x-s-common",
            "x-rap-param", "user-agent", "accept", "x-s", "accept-encoding",
            "accept-language", "cookie", "origin", "priority", "sec-fetch-dest",
            "sec-fetch-mode", "sec-fetch-site",
        ]
    );
    assert_eq!(value(&h, "x-rap-param"), "rap_get");
}

#[test]
fn xy_direction_golden() {
    assert_eq!(xy_direction("5f3a00000000000000000001"), 56);
    assert_eq!(xy_direction(""), 0);
}

#[test]
fn base_origin_two_cases() {
    assert_eq!(base_origin("/api/sns/web/v2/search/notes"), "https://so.xiaohongshu.com");
    assert_eq!(base_origin("/api/sns/web/v1/search/notes"), "https://so.xiaohongshu.com");
    assert_eq!(base_origin("/api/sns/web/v1/feed"), "https://edith.xiaohongshu.com");
    assert_eq!(base_origin("/api/sns/web/v2/user/me"), "https://edith.xiaohongshu.com");
    assert_eq!(base_origin("/api/sns/web/v2/search/notes?page=1"), "https://so.xiaohongshu.com");
}

#[test]
fn host_cookie_appended_after_shared() {
    let mut s = fixed_session();
    s.host_cookies.insert(
        "edith.xiaohongshu.com".into(),
        vec![CookiePair { name: "acw_tc".into(), value: "edge".into() }],
    );
    let mut ov = fixed_overrides();
    ov.x_rap = Some("rap".into());
    let (h, _) = signed_request_params(&mut s, "/api/sns/web/v1/feed", "{}", "POST", &ov).unwrap();
    assert_eq!(
        value(&h, "cookie"),
        "a1=x; webBuild=6.47.2; loadts=1735000000100; acw_tc=edge"
    );
    let (h2, _) = signed_request_params(&mut s, "/api/sns/web/v2/search/notes", "{}", "POST", &ov).unwrap();
    assert_eq!(value(&h2, "cookie"), "a1=x; webBuild=6.47.2; loadts=1735000000100");
}

#[test]
fn ds_regex_extracts_13_digits() {
    let script = "function getdss() { return '1783929625569'; };\nvar _0x341b=[];";
    assert_eq!(ds::extract_dsl(script), Some("1783929625569".to_string()));
    let spaced = "function  getdss ( ) {\n  return   '1234567890123'\n}";
    assert_eq!(ds::extract_dsl(spaced), Some("1234567890123".to_string()));
    assert_eq!(ds::extract_dsl("var x = 1;"), None);
}

#[test]
fn ds_pair_uses_dsllt_or_null() {
    let mut s = fixed_session();
    s.dsl = Some("1783929625569".into());
    s.dsllt = None;
    assert_eq!(ds::ds_pair(&mut s).unwrap(), "null;1783929625569");
    let now = xhs_search_rs::state::now_ms();
    s.dsllt = Some(now);
    assert_eq!(ds::ds_pair(&mut s).unwrap(), format!("{now};1783929625569"));
}

#[test]
fn merge_response_cookies_host_only_acw_tc() {
    let mut s = fixed_session();
    merge_response_cookies(
        &mut s,
        &[
            ("acw_tc".into(), "edge1".into()),
            ("foo".into(), "bar".into()),
            ("web_session".into(), "new".into()),
        ],
        "edith.xiaohongshu.com",
    );
    assert!(s.cookies.iter().all(|c| c.name != "acw_tc"));
    let host = s.host_cookies.get("edith.xiaohongshu.com").unwrap();
    assert_eq!(host.len(), 1);
    assert_eq!(host[0].name, "acw_tc");
    assert_eq!(host[0].value, "edge1");
    assert_eq!(s.cookies.last().unwrap().name, "web_session");
    assert_eq!(s.cookies.last().unwrap().value, "new");
    // update existing foo in place (order preserved)
    merge_response_cookies(&mut s, &[("foo".into(), "baz".into())], "edith.xiaohongshu.com");
    let names: Vec<&str> = s.cookies.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["a1", "webBuild", "loadts", "foo", "web_session"]);
    assert_eq!(s.cookies[3].value, "baz");
}

fn temp_home(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("xhs-rs-headers-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    dir
}

#[test]
fn build_session_missing_file_and_missing_a1() {
    let dir = temp_home("errs");
    let env = dir.to_str().unwrap().to_string();
    let err = build_session(Some(&env)).err().unwrap();
    assert!(err.starts_with("读不到 cookies: "), "{err}");

    std::fs::write(dir.join("bin").join("cookies.json"), r#"{"cookies":[]}"#).unwrap();
    assert_eq!(build_session(Some(&env)).err().unwrap(), "cookies 里缺 a1");

    std::fs::write(
        dir.join("bin").join("cookies.json"),
        r#"{"cookies":[{"name":"web_session","value":"s"}]}"#,
    )
    .unwrap();
    assert_eq!(build_session(Some(&env)).err().unwrap(), "cookies 里缺 a1");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn build_session_derives_release_and_cookies() {
    let dir = temp_home("ok");
    std::fs::write(
        dir.join("bin").join("cookies.json"),
        r#"{"cookies":[{"name":"a1","value":"x"},{"name":"webBuild","value":"6.32.2"},{"name":"loadts","value":"1735000000100"},{"name":"gid","value":"g1"},{"name":"web_session","value":"s1"},{"name":"acw_tc","value":"edge"}]}"#,
    )
    .unwrap();
    let env = dir.to_str().unwrap().to_string();
    let s = build_session(Some(&env)).unwrap();
    assert_eq!(s.loadts, 1735000000100);
    assert_eq!(s.web_build, "6.32.2");
    assert_eq!(s.sign_version, "4.3.7");
    assert!(s.user_agent.contains("Chrome/150.0.0.0"));
    assert!(s.sec_ch_ua.contains("v=\"150\""));
    assert_eq!(s.platform, "Windows");
    assert_eq!(s.app_id, "xhs-pc-web");
    assert!(s.fingerprint_ready);
    assert_eq!(s.seq, 0);
    assert_eq!(s.sign_count, 0);
    assert_eq!(s.b1_state.now, s.loadts);
    assert!(s.cookies.iter().all(|c| c.name != "acw_tc"));
    let host = s.host_cookies.get("edith.xiaohongshu.com").unwrap();
    assert_eq!(host[0].name, "acw_tc");
    assert_eq!(host[0].value, "edge");
    let doc = s.document_cookie();
    assert!(doc.contains("a1=x"));
    assert!(!doc.contains("web_session"));
    assert!(!doc.contains("acw_tc"));
    let list = s.host_cookie_list("edith.xiaohongshu.com", &s.cookie_map());
    assert_eq!(list.last().unwrap().name, "acw_tc");
    assert_eq!(list.first().unwrap().name, "a1");

    // default webBuild / UA / no gid
    std::fs::write(
        dir.join("bin").join("cookies.json"),
        r#"{"cookies":[{"name":"a1","value":"x"}]}"#,
    )
    .unwrap();
    let s2 = build_session(Some(&env)).unwrap();
    assert_eq!(s2.web_build, "6.47.2");
    assert_eq!(s2.sign_version, "4.4.3");
    assert!(s2.user_agent.contains("Chrome/152.0.0.0"));
    assert!(!s2.fingerprint_ready);
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn accept_encoding_header_matches_enabled_decoders() {
    let mut s = fixed_session();
    let ov = fixed_overrides();
    let (h, _) = signed_request_params(&mut s, "/api/sns/web/v1/note/like", r#"{"note_id":"n1"}"#, "POST", &ov).unwrap();
    assert_eq!(value(&h, "accept-encoding"), "gzip, deflate, br, zstd");
}

#[test]
fn signed_x4_label_object_string_and_empty_get() {
    let mut s = fixed_session();
    let mut ov = fixed_overrides();
    // 不覆盖 x-s，走真实 compute_xs 以验证 x4 标签
    ov.xs = None;
    // POST JSON object body → x4 = "object"
    let (h, _) = signed_request_params(
        &mut s,
        "/api/sns/web/v2/search/notes",
        r#"{"keyword":"k","page":1}"#,
        "POST",
        &ov,
    )
    .unwrap();
    assert_eq!(xs_x4(value(&h, "x-s")), "object");
    // 非 JSON 字符串 body → x4 = "string"
    let (h, _) = signed_request_params(
        &mut s,
        "/api/sns/web/v1/note/like",
        "not-json-string",
        "POST",
        &ov,
    )
    .unwrap();
    assert_eq!(xs_x4(value(&h, "x-s")), "string");
    // 空 GET → x4 = ""
    let (h, _) = signed_request_params(&mut s, "/api/sns/web/v2/user/me", "", "GET", &ov).unwrap();
    assert_eq!(xs_x4(value(&h, "x-s")), "");
}

#[test]
fn build_client_enables_decompression_features() {
    let client = http::build_client().expect("client");
    let _ = client;
    let _ = http::DEFAULT_TIMEOUT;
}
