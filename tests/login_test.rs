use std::convert::Infallible;

use indexmap::IndexMap;
use md5::{Digest, Md5};
use rand::{RngExt, TryRng};
use serde_json::json;
use xhs_search_rs::crypto::a1::{A1_CHARSET, crc32_ieee, generate_a1, web_id};
use xhs_search_rs::login::{
    PendingLogin, build_login_headers, clear_pending_state, login_verify, map_user_me_guest,
    pending_path, read_pending, serialize_cookies_json, write_pending,
};
use xhs_search_rs::sign::mns::{PackInput, sign_mns0101, sign_mns0201, sign_mns0301};
use xhs_search_rs::websectiga::generate_websectiga;

struct StepRng {
    n: u32,
}

impl TryRng for StepRng {
    type Error = Infallible;
    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        let v = self.n;
        self.n = self.n.wrapping_add(1);
        Ok(v.wrapping_mul(0x9E37_79B9).wrapping_add(0x7F4A_7C15))
    }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let hi = self.try_next_u32()? as u64;
        let lo = self.try_next_u32()? as u64;
        Ok((hi << 32) | lo)
    }
    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        for b in dst {
            *b = self.try_next_u32()? as u8;
        }
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn generate_a1_is_52_chars_and_crc32_matches() {
    let now = 1_735_000_000_000u64;
    let ts_hex = format!("{now:x}");
    let mut rng = StepRng { n: 0 };
    let a1 = generate_a1(now, &mut rng);
    assert_eq!(a1.len(), 52, "a1 必须截前 52 字符");
    assert!(a1.starts_with(&ts_hex), "a1 以 ts_hex 开头: {a1}");
    let mut rng2 = StepRng { n: 0 };
    let random: String = (0..30)
        .map(|_| A1_CHARSET.as_bytes()[rng2.random_range(0..A1_CHARSET.len())] as char)
        .collect();
    assert_eq!(random.len(), 30);
    assert!(random.chars().all(|c| A1_CHARSET.contains(c)));
    let a_part = format!("{ts_hex}{random}50000");
    let crc = crc32_ieee(a_part.as_bytes());
    let full = format!("{a_part}{crc}");
    assert_eq!(a1, full[..52].to_string());
    let mut h = Md5::new();
    h.update(a1.as_bytes());
    assert_eq!(web_id(&a1), hex(&h.finalize()));
    assert_eq!(web_id(&a1).len(), 32);
}

#[test]
fn generate_a1_is_deterministic_for_same_rng() {
    let now = 1_735_000_000_000u64;
    let a = generate_a1(now, &mut StepRng { n: 7 });
    let b = generate_a1(now, &mut StepRng { n: 7 });
    assert_eq!(a, b);
    assert_eq!(a.len(), 52);
}

#[test]
fn crc32_matches_known_vectors() {
    assert_eq!(crc32_ieee(b""), 0);
    assert_eq!(crc32_ieee(b"123456789"), 0xcbf4_3926);
    assert_eq!(crc32_ieee("你好".as_bytes()), 0x50a2_b841);
}

#[test]
fn cookies_json_matches_python_indent1() {
    let cookies = vec![
        ("a1".to_string(), "abc123".to_string()),
        ("web_session".to_string(), String::new()),
        ("websectiga".to_string(), "中文值\"引号\\斜杠".to_string()),
        (String::new(), "skip".to_string()),
    ];
    let expected = "{\n \"cookies\": [\n  {\n   \"name\": \"a1\",\n   \"value\": \"abc123\"\n  },\n  {\n   \"name\": \"web_session\",\n   \"value\": \"\"\n  },\n  {\n   \"name\": \"websectiga\",\n   \"value\": \"中文值\\\"引号\\\\斜杠\"\n  }\n ]\n}";
    assert_eq!(serialize_cookies_json(&cookies).unwrap(), expected);
    let empty = serialize_cookies_json(&[]).unwrap();
    assert_eq!(empty, "{\n \"cookies\": []\n}");
}

#[test]
fn pending_state_roundtrip() {
    let dir = std::env::temp_dir().join(format!("xhs-login-pending-{}", std::process::id()));
    let path = dir.join("bin").join(".pending_login.json");
    let _ = std::fs::remove_file(&path);
    assert!(read_pending(&path).unwrap().is_none());
    let mut cookies = IndexMap::new();
    cookies.insert("a1".to_string(), "v1".to_string());
    cookies.insert("web_session".to_string(), String::new());
    cookies.insert("websectiga".to_string(), "中文".to_string());
    let pending = PendingLogin {
        phone: "13800000000".to_string(),
        cookies,
    };
    write_pending(&path, &pending).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        "{\"phone\":\"13800000000\",\"cookies\":{\"a1\":\"v1\",\"web_session\":\"\",\"websectiga\":\"中文\"}}"
    );
    let got = read_pending(&path).unwrap().unwrap();
    assert_eq!(got, pending);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn map_user_me_guest_requires_strict_false() {
    assert!(map_user_me_guest(&json!({"success": true, "data": {"guest": false, "nickname": "n"}})));
    assert!(!map_user_me_guest(&json!({"data": {"guest": true}})));
    assert!(!map_user_me_guest(&json!({"data": {}})));
    assert!(!map_user_me_guest(&json!({"data": {"guest": null}})));
    assert!(!map_user_me_guest(&json!({"data": {"guest": "false"}})));
    assert!(!map_user_me_guest(&json!({"data": {"guest": 0}})));
    assert!(!map_user_me_guest(&json!({})));
}

fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter().map(|(k, x)| (k.to_string(), x.to_string())).collect()
}

fn names(h: &[(String, String)]) -> Vec<&str> {
    h.iter().map(|(k, _)| k.as_str()).collect()
}

fn value<'a>(h: &'a [(String, String)], name: &str) -> &'a str {
    h.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or("")
}

#[test]
fn build_login_headers_post_order_with_trace() {
    let headers = pairs(&[
        ("sec-ch-ua-platform", "\"Windows\""),
        ("referer", "https://www.xiaohongshu.com/"),
        ("sec-ch-ua", "ua"),
        ("sec-ch-ua-mobile", "?0"),
        ("x-t", "1"),
        ("x-s-common", "c"),
        ("user-agent", "u"),
        ("accept", "a"),
        ("content-type", "ct"),
        ("x-s", "s"),
        ("accept-language", "zh-CN,zh;q=0.9"),
        ("origin", "https://www.xiaohongshu.com"),
        ("priority", "u=1, i"),
        ("sec-fetch-dest", "empty"),
        ("sec-fetch-mode", "cors"),
        ("sec-fetch-site", "same-site"),
        ("x-xray-traceid", "xray"),
        ("x-b3-traceid", "b3"),
    ]);
    let h = build_login_headers(&headers, Some("a1=v"), "post").unwrap();
    assert_eq!(
        names(&h),
        vec![
            "sec-ch-ua-platform", "referer", "sec-ch-ua", "x-xray-traceid",
            "sec-ch-ua-mobile", "x-t", "x-b3-traceid", "x-s-common", "user-agent",
            "accept", "content-type", "x-s", "accept-encoding", "accept-language",
            "cookie", "origin", "priority", "sec-fetch-dest", "sec-fetch-mode",
            "sec-fetch-site",
        ]
    );
    assert_eq!(value(&h, "cookie"), "a1=v");
    assert_eq!(value(&h, "accept-encoding"), "gzip, deflate, br, zstd");
}

#[test]
fn build_login_headers_get_drops_content_type_and_requires_cookie() {
    let headers = pairs(&[
        ("sec-ch-ua-platform", "\"Windows\""),
        ("referer", "https://www.xiaohongshu.com/"),
        ("sec-ch-ua", "ua"),
        ("sec-ch-ua-mobile", "?0"),
        ("x-t", "1"),
        ("x-s-common", "c"),
        ("user-agent", "u"),
        ("accept", "a"),
        ("x-s", "s"),
        ("accept-language", "zh-CN,zh;q=0.9"),
        ("origin", "https://www.xiaohongshu.com"),
        ("priority", "u=1, i"),
        ("sec-fetch-dest", "empty"),
        ("sec-fetch-mode", "cors"),
        ("sec-fetch-site", "same-site"),
        ("x-xray-traceid", "xray"),
        ("x-b3-traceid", "b3"),
    ]);
    let h = build_login_headers(&headers, Some("a1=v"), "get").unwrap();
    assert_eq!(
        names(&h),
        vec![
            "sec-ch-ua-platform", "referer", "sec-ch-ua", "x-xray-traceid",
            "sec-ch-ua-mobile", "x-t", "x-b3-traceid", "x-s-common", "user-agent",
            "accept", "x-s", "accept-encoding", "accept-language", "cookie",
            "origin", "priority", "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site",
        ]
    );
    assert_eq!(value(&h, "cookie"), "a1=v");
    // signed 类请求缺 cookie 必须报契约错误（仅 navigation 允许无 cookie）
    for kind in ["get", "post"] {
        let err = build_login_headers(&headers, None, kind).unwrap_err();
        assert!(err.contains("missing") && err.contains("cookie"), "{kind}: {err}");
    }
    // post kind 但无 content-type：从 order 中移除，不报错
    let h2 = build_login_headers(&headers, Some("a1=v"), "post").unwrap();
    assert!(!names(&h2).contains(&"content-type"));
    assert_eq!(value(&h2, "cookie"), "a1=v");
}

#[test]
fn login_header_signed_kinds_require_cookie() {
    let base = pairs(&[
        ("sec-ch-ua-platform", "\"Windows\""),
        ("referer", "https://www.xiaohongshu.com/"),
        ("sec-ch-ua", "ua"),
        ("sec-ch-ua-mobile", "?0"),
        ("x-t", "1"),
        ("x-s-common", "c"),
        ("user-agent", "u"),
        ("accept", "a"),
        ("content-type", "ct"),
        ("x-s", "s"),
        ("accept-language", "zh-CN,zh;q=0.9"),
        ("origin", "https://www.xiaohongshu.com"),
        ("priority", "u=1, i"),
        ("sec-fetch-dest", "empty"),
        ("sec-fetch-mode", "cors"),
        ("sec-fetch-site", "same-site"),
        ("x-xray-traceid", "xray"),
        ("x-b3-traceid", "b3"),
    ]);
    let err = build_login_headers(&base, None, "post").unwrap_err();
    assert!(err.contains("cookie"), "post: {err}");
    assert!(build_login_headers(&base, Some("a1=v"), "post").is_ok());
    let get_base: Vec<(String, String)> = base
        .iter()
        .filter(|(k, _)| k != "content-type")
        .cloned()
        .collect();
    let err = build_login_headers(&get_base, None, "get").unwrap_err();
    assert!(err.contains("cookie"), "get: {err}");
    assert!(build_login_headers(&get_base, Some("a1=v"), "get").is_ok());
}

#[test]
fn build_login_headers_security_and_sem_orders() {
    let base = pairs(&[
        ("sec-ch-ua-platform", "\"Windows\""),
        ("referer", "https://www.xiaohongshu.com/"),
        ("sec-ch-ua", "ua"),
        ("sec-ch-ua-mobile", "?0"),
        ("x-t", "1"),
        ("x-s-common", "c"),
        ("user-agent", "u"),
        ("accept", "a"),
        ("content-type", "ct"),
        ("x-s", "s"),
        ("accept-language", "zh-CN,zh;q=0.9"),
        ("origin", "https://www.xiaohongshu.com"),
        ("priority", "u=1, i"),
        ("sec-fetch-dest", "empty"),
        ("sec-fetch-mode", "cors"),
        ("sec-fetch-site", "same-site"),
    ]);
    let sec = build_login_headers(&base, Some("a1=v"), "security").unwrap();
    assert_eq!(
        names(&sec),
        vec![
            "sec-ch-ua-platform", "referer", "sec-ch-ua", "sec-ch-ua-mobile", "x-t",
            "x-s-common", "user-agent", "accept", "content-type", "x-s",
            "accept-encoding", "accept-language", "cookie", "origin", "priority",
            "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site",
        ]
    );
    let sem = build_login_headers(&base, None, "sem").unwrap();
    assert_eq!(
        names(&sem),
        vec![
            "sec-ch-ua-platform", "referer", "sec-ch-ua", "sec-ch-ua-mobile", "x-t",
            "x-s-common", "user-agent", "accept", "content-type", "x-s",
            "accept-encoding", "accept-language", "origin", "priority",
            "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site",
        ]
    );
    let honeypot_headers = pairs(&[
        ("sec-ch-ua-platform", "\"Windows\""),
        ("referer", "https://www.xiaohongshu.com/"),
        ("user-agent", "u"),
        ("accept", "a"),
        ("sec-ch-ua", "ua"),
        ("content-type", "ct"),
        ("sec-ch-ua-mobile", "?0"),
        ("accept-language", "zh-CN,zh;q=0.9"),
        ("origin", "https://www.xiaohongshu.com"),
        ("priority", "u=1, i"),
        ("sec-fetch-dest", "empty"),
        ("sec-fetch-mode", "cors"),
        ("sec-fetch-site", "same-site"),
    ]);
    let hp = build_login_headers(&honeypot_headers, Some("a1=v"), "honeypot").unwrap();
    assert_eq!(
        names(&hp),
        vec![
            "sec-ch-ua-platform", "referer", "user-agent", "accept", "sec-ch-ua",
            "content-type", "sec-ch-ua-mobile", "accept-encoding", "accept-language",
            "cookie", "origin", "priority", "sec-fetch-dest", "sec-fetch-mode",
            "sec-fetch-site",
        ]
    );
    assert_eq!(value(&hp, "cookie"), "a1=v");
}

#[test]
fn build_login_headers_navigation_optional_cookie_and_missing_error() {
    let nav = pairs(&[
        ("upgrade-insecure-requests", "1"),
        ("user-agent", "u"),
        ("sec-ch-ua", "ua"),
        ("sec-ch-ua-mobile", "?0"),
        ("sec-ch-ua-platform", "\"Windows\""),
        ("accept", "text/html"),
        ("accept-language", "zh-CN,zh;q=0.9"),
        ("priority", "u=0, i"),
        ("sec-fetch-dest", "document"),
        ("sec-fetch-mode", "navigate"),
        ("sec-fetch-site", "none"),
        ("sec-fetch-user", "?1"),
    ]);
    let h1 = build_login_headers(&nav, None, "navigation").unwrap();
    assert!(!names(&h1).contains(&"cookie"));
    assert_eq!(value(&h1, "accept-encoding"), "gzip, deflate, br, zstd");
    let h2 = build_login_headers(&nav, Some("abRequestId=1"), "navigation").unwrap();
    assert_eq!(value(&h2, "cookie"), "abRequestId=1");
    let missing = pairs(&[("referer", "https://www.xiaohongshu.com/")]);
    let err = build_login_headers(&missing, Some("a1=v"), "post").unwrap_err();
    assert!(err.contains("missing"), "{err}");
}

fn golden_pack() -> PackInput {
    PackInput {
        api: "/api/redcaptcha/v2/getconfig".into(),
        data: "{}".into(),
        full_len: 0,
        a1: "a1test0123456789abcdefghijklmnopqrstuv".into(),
        app_id: "xhs-pc-web".into(),
        device_tag: "a3".into(),
        version: 0x1234_5678,
        ts: 1_735_000_000_300,
        loadts: 1_735_000_000_100,
        seq: 3,
        env_const: 1322,
        env_fp_tail: [0xf8, 0x53, 0x67, 0x67, 0xc9, 0xb5, 0x81, 0x63, 0x5e, 0x07, 0x4f, 0xa8, 0x41, 0x15],
    }
}

#[test]
fn mns_tiers_match_node_golden() {
    let p = golden_pack();
    assert_eq!(
        sign_mns0301(&p).unwrap(),
        "mns0301_gRaKqMGsr9G+yqvhot0idENGtT2zR85V17jxYiAI2jnr7I4d8TeNYUbXJntIopnFJtr6mVNJ1VSkIYT3VuvfziE416Fw+edyFW+tVtyWIKTBwKDIAKGUCtI+aIq3dla8Neet158nUoBiW8P4Zo8IsC/fyXMSCGVf0mZwdGQNmoEjNv=="
    );
    assert_eq!(
        sign_mns0101(&p).unwrap(),
        "mns0101_u1ti7uK/QZeGRR4EkzpPRgzoQ5EHzp8Hoa8GhpTdbvFGjYOOgTETSTTccM7mZaXLaoDxwBCSPlWZWNR2Oyfe5tRgSCC8ePDvC+Ybim9nIYLICSJd137WE4EEFE2h+M6PSJwdg0HZjpId66S1TktNFIugvLdM0EZvH0dyoI9c37Pofv+4ej"
    );
    assert_eq!(
        sign_mns0201(&p).unwrap(),
        "mns0201_0V/YrJU3cM+BflQxDfoyik/7r2A2KCOo7DkglhrS2a5BJDqNVxYFVXCUZU14mY9UeYH4b4WulzPWt8pJ8zQZuSahuoiChdtiCtinksXmjqZylrQBg+9W36cp/ppaPGSgL9isq6CuO3R6zk7te1FU+MnADyKA+ZcoNe+PKz7uR39yDBOHCqLv89=="
    );
}

fn websectiga_fixture() -> String {
    let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let mut js = String::new();
    js.push_str("var boot = function(){ return function(w, o){ w.seccallback('");
    js.push_str(token);
    js.push_str("'); }; };\nboot()(window,{});\n");
    while js.len() < 1100 {
        js.push_str("/* offline fixture padding */\n");
    }
    js
}

#[test]
fn websectiga_runs_offline_fixture() {
    let js = websectiga_fixture();
    assert!(js.len() >= 1000);
    let token = generate_websectiga(
        &js,
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/152.0.0.0 Safari/537.36",
        "Win32",
        "https://www.xiaohongshu.com/explore",
    )
    .unwrap();
    assert_eq!(token, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
    let err = generate_websectiga("short", "ua", "Win32", "https://www.xiaohongshu.com/").unwrap_err();
    assert!(err.contains("invalid scripting JSVMP code"), "{err}");
}

#[test]
fn websectiga_realistic_jsvmp_matches_reference_cli() {
    // 对比参考 websectiga_cli.js 在同一脚本/UA/平台/页面上跑出的确定性结果
    // （期望值由参考 CLI 离线生成，未联网；输入见 tests/fixtures/websectiga_realistic.js）。
    let js = include_str!("fixtures/websectiga_realistic.js");
    let token = generate_websectiga(
        js,
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/152.0.0.0 Safari/537.36",
        "Win32",
        "https://www.xiaohongshu.com/explore",
    )
    .unwrap();
    assert_eq!(
        token,
        "cb1e6cf51a467c6a0abfb6130abfb6130de48ddd26ac018c865aa39ed210bb4f"
    );
}

#[test]
fn login_verify_without_pending_returns_json() {
    let dir = std::env::temp_dir().join(format!("xhs-login-verify-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let res = xhs_search_rs::http::block_on(login_verify(
        Some(dir.to_str().unwrap()),
        "13800000000",
        "123456",
    ))
    .unwrap();
    assert_eq!(res["ok"], json!(false));
    assert_eq!(res["msg"], json!("没有待验证的登录会话，先跑 send"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn login_signing_tier_selection_matches_reference_profiles() {
    use xhs_search_rs::state::{login_mns_profile, resolve_mns_tier};
    // 冷启动 security 接口走 0201，登录/激活走 0101，指纹就绪后统一 0301。
    assert_eq!(resolve_mns_tier("/api/sec/v1/scripting", false), "0201");
    assert_eq!(resolve_mns_tier("/api/redcaptcha/v2/getconfig", false), "0201");
    assert_eq!(resolve_mns_tier("/data/sem_sdk", false), "0201");
    assert_eq!(resolve_mns_tier("/api/sns/web/v1/login/activate", false), "0101");
    assert_eq!(resolve_mns_tier("/api/sns/web/v2/user/me", false), "0101");
    assert_eq!(resolve_mns_tier("/api/sec/v1/scripting", true), "0301");
    assert_eq!(login_mns_profile("security_initial").unwrap().tier, "0201");
    assert_eq!(login_mns_profile("security_callback").unwrap().tier, "0101");
    assert_eq!(login_mns_profile("activate").unwrap().tier, "0101");
    assert_eq!(login_mns_profile("webprofile").unwrap().tier, "0301");
    assert!(login_mns_profile("unknown").is_err());
}

#[test]
fn clear_pending_state_removes_pending_file_idempotently() {
    let dir = std::env::temp_dir().join(format!("xhs-login-clear-{}", std::process::id()));
    let paths = xhs_search_rs::config::resolve_paths(Some(dir.to_str().unwrap()));
    let path = pending_path(&paths);
    let _ = std::fs::remove_dir_all(&dir);
    let mut cookies = IndexMap::new();
    cookies.insert("a1".to_string(), "v".to_string());
    write_pending(&path, &PendingLogin { phone: "13800000000".to_string(), cookies }).unwrap();
    assert!(path.exists());
    clear_pending_state(Some(dir.to_str().unwrap()));
    assert!(!path.exists());
    // 文件不存在时也幂等成功
    clear_pending_state(Some(dir.to_str().unwrap()));
    std::fs::remove_dir_all(&dir).ok();
}
