//! Task 3: fetch --note 直读与 token 解析测试（子进程隔离 XHS_HOME + 本地 mock）。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;

use xhs_cli::cli::resolve_note_target;
use xhs_cli::token_index::save_search_tokens;

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xhs-fetch-note-test-{}-{tag}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    dir
}

struct MockServer {
    pub base_url: String,
    pub conns: Arc<AtomicUsize>,
    pub requests: Arc<Mutex<Vec<(String, String)>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn spawn_routed_mock() -> MockServer {
    spawn_mock_with_feed("200 OK", "", "__DEFAULT_NOTE__")
}

fn spawn_mock_with_feed(
    feed_status: &str,
    feed_extra_headers: &str,
    feed_body: &str,
) -> MockServer {
    let feed_status = feed_status.to_string();
    let feed_extra_headers = feed_extra_headers.to_string();
    let feed_body = feed_body.to_string();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let conns = Arc::new(AtomicUsize::new(0));
    let requests = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let c2 = conns.clone();
    let r2 = requests.clone();
    let s2 = stop.clone();
    let handle = std::thread::spawn(move || {
        while !s2.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    c2.fetch_add(1, Ordering::SeqCst);
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let mut raw: Vec<u8> = Vec::new();
                    let mut buf = [0u8; 4096];
                    loop {
                        match stream.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                raw.extend_from_slice(&buf[..n]);
                                let s = String::from_utf8_lossy(&raw);
                                if let Some(pos) = s.find("\r\n\r\n") {
                                    let head = &s[..pos];
                                    let mut cl = 0usize;
                                    for line in head.lines() {
                                        let lower = line.to_ascii_lowercase();
                                        if let Some(v) = lower.strip_prefix("content-length:") {
                                            cl = v.trim().parse().unwrap_or(0);
                                        }
                                    }
                                    if raw.len() >= pos + 4 + cl {
                                        break;
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let text = String::from_utf8_lossy(&raw).to_string();
                    let first_line = text.lines().next().unwrap_or("").to_string();
                    let method = first_line.split_whitespace().next().unwrap_or("").to_string();
                    let path = first_line.split_whitespace().nth(1).unwrap_or("").to_string();
                    let body_str = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
                    r2.lock().unwrap().push((method.clone(), format!("{path} BODY={body_str}")));
                    let body = if path.starts_with("/api/sns/web/v2/user/me") {
                        serde_json::json!({"success": true, "data": {"user_id": "mock-user-1"}})
                    } else if path.starts_with("/api/sns/web/v1/feed") && feed_body == "__DEFAULT_NOTE__" {
                        serde_json::json!({
                            "success": true,
                            "data": {"items": [{
                                "id": "68abc123",
                                "note_card": {
                                    "title": "Mock 标题",
                                    "desc": "Mock 正文内容",
                                    "type": "normal",
                                    "user": {"nickname": "测试作者"},
                                    "interact_info": {"liked_count": "10", "collected_count": "2", "comment_count": "3"},
                                    "image_list": []
                                }
                            }]}
                        })
                    } else if path.starts_with("/api/sns/web/v2/comment/page") {
                        serde_json::json!({
                            "success": true,
                            "data": {
                                "has_more": true,
                                "cursor": "next-page-cursor",
                                "comments": [{
                                    "id": "c1",
                                    "content": "一级评论甲",
                                    "like_count": 5,
                                    "ip_location": "上海",
                                    "user_info": {"nickname": "评论者甲"},
                                    "sub_comment_has_more": true,
                                    "sub_comment_cursor": "sub-cursor-1",
                                    "sub_comments": [{"id": "s1", "content": "已有子评论", "like_count": 1, "user_info": {"nickname": "子评论者"}}]
                                }]
                            }
                        })
                    } else if path.starts_with("/api/sns/web/v2/comment/sub/page") {
                        serde_json::json!({"success": true, "data": {"has_more": false, "comments": []}})
                    } else {
                        serde_json::json!({"success": true, "data": {}})
                    };
                    let is_custom_feed = path.starts_with("/api/sns/web/v1/feed") && feed_body != "__DEFAULT_NOTE__";
                    let (status_line, extra_block, b) = if is_custom_feed {
                        let extra = if feed_extra_headers.is_empty() {
                            String::new()
                        } else {
                            format!("{}\r\n", feed_extra_headers)
                        };
                        (feed_status.as_str(), extra, feed_body.clone())
                    } else {
                        ("200 OK", String::new(), body.to_string())
                    };
                    let resp = format!(
                        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra_block}\r\n{}",
                        b.len(),
                        b
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    MockServer {
        base_url: format!("http://{addr}"),
        conns,
        requests,
        stop,
        handle: Some(handle),
    }
}

fn run_fetch(home: &Path, args: &[&str], override_url: Option<&str>) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xhs-cli"));
    cmd.arg("fetch").args(args);
    cmd.env("XHS_HOME", home);
    cmd.env("USERPROFILE", home);
    cmd.env("HOME", home);
    cmd.env_remove("XHS_EDITH_BASE_URL_OVERRIDE");
    if let Some(u) = override_url {
        cmd.env("XHS_EDITH_BASE_URL_OVERRIDE", u);
    }
    cmd.output().expect("run xhs-cli fetch")
}

#[test]
fn resolve_url_with_token_uses_url_token() {
    let got = resolve_note_target(
        "https://www.xiaohongshu.com/explore/68abc123?xsec_token=ABxyz&xsec_source=pc_search",
        None,
        Some("cached"),
    );
    assert_eq!(got, Ok(("68abc123".into(), "ABxyz".into())));
}

#[test]
fn resolve_bare_id_prefers_explicit_then_cache() {
    let id = "68abc1234567890abcdef123456";
    assert_eq!(
        resolve_note_target(id, Some("explicit-tok"), Some("cached-tok")),
        Ok((id.to_string(), "explicit-tok".to_string()))
    );
    assert_eq!(
        resolve_note_target(id, None, Some("cached-tok")),
        Ok((id.to_string(), "cached-tok".to_string()))
    );
}

#[test]
fn resolve_bare_id_without_token_errors() {
    let err = resolve_note_target("68abc1234567890abcdef123456", None, None).unwrap_err();
    assert!(err.contains("xsec_token"), "错误消息需含 xsec_token: {err}");
    for bad in ["abc/../x", "abc?def=1", "abc def", "a\\b", "", "a.b", "abc:def", "中文字符abc", &"a".repeat(33)] {
        assert!(resolve_note_target(bad, Some("tok"), Some("cached")).is_err(), "{bad:?} 应被拒绝");
    }
}

#[test]
fn fetch_note_without_token_makes_zero_network_calls() {
    let home = tmp_home("no-token");
    let mock = spawn_routed_mock();
    let out = run_fetch(
        &home,
        &["--note", "68abc1234567890abcdef123456"],
        Some(&mock.base_url),
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(mock.conns.load(Ordering::SeqCst), 0, "无 token 时不得发起任何网络连接");
    assert!(!String::from_utf8_lossy(&out.stderr).is_empty(), "应在 stderr 提示缺少 xsec_token");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn fetch_note_invalid_target_or_multi_token_exits_2_without_network() {
    let home = tmp_home("bad-args");
    write_valid_cookies(&home);
    let mock = spawn_routed_mock();
    let out = run_fetch(&home, &["--note", "abc/../x"], Some(&mock.base_url));
    assert_eq!(out.status.code(), Some(2), "含斜杠非法 note_id 应退出码 2");
    let out2 = run_fetch(
        &home,
        &["--note", "abc1", "--note", "abc2", "--token", "T"],
        Some(&mock.base_url),
    );
    assert_eq!(out2.status.code(), Some(2), "多个 --note 带 --token 应退出码 2");
    let out3 = run_fetch(&home, &["--note"], Some(&mock.base_url));
    assert_eq!(out3.status.code(), Some(2), "--note 缺值应退出码 2");
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(mock.conns.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_dir_all(&home);
}


fn count_feed_posts(mock: &MockServer) -> usize {
    mock.requests
        .lock()
        .unwrap()
        .iter()
        .filter(|(m, p)| m == "POST" && p.starts_with("/api/sns/web/v1/feed"))
        .count()
}

#[test]
fn fetch_note_http_461_exits_5_with_verify_info_and_single_feed_request() {
    let home = tmp_home("risk-461");
    write_valid_cookies(&home);
    let mock = spawn_mock_with_feed(
        "461 Unauthorized",
        "verifytype: 60\r\nverifyuuid: test-uuid-123",
        "{\"success\":false,\"code\":300012,\"msg\":\"risk\"}",
    );
    let out_dir = home.join("out-461");
    let out = run_fetch(
        &home,
        &[
            "--note",
            "https://www.xiaohongshu.com/explore/68abc123?xsec_token=ABxyz",
            "--comments",
            "--out",
            out_dir.to_str().unwrap(),
        ],
        Some(&mock.base_url),
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert_eq!(out.status.code(), Some(5), "stderr={stderr}");
    assert!(stderr.contains("60") || stderr.contains("test-uuid-123"), "stderr 应带 verify_type/verify_uuid: {stderr}");
    assert!(!stderr.contains("mock-a1") && !stderr.contains("mock-ws"), "stderr 不得泄漏 cookie: {stderr}");
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(count_feed_posts(&mock), 1, "风控后不得重发 feed");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn fetch_note_body_300012_exits_5() {
    let home = tmp_home("risk-300012");
    write_valid_cookies(&home);
    let mock = spawn_mock_with_feed("200 OK", "", "{\"success\":false,\"code\":300012,\"msg\":\"risk\"}");
    let out = run_fetch(
        &home,
        &["--note", "https://www.xiaohongshu.com/explore/68abc123?xsec_token=ABxyz"],
        Some(&mock.base_url),
    );
    assert_eq!(out.status.code(), Some(5), "stderr={}", String::from_utf8_lossy(&out.stderr));
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(count_feed_posts(&mock), 1);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn fetch_note_body_minus_100_exits_3() {
    let home = tmp_home("login-100");
    write_valid_cookies(&home);
    let mock = spawn_mock_with_feed("200 OK", "", "{\"success\":false,\"code\":-100,\"msg\":\"login\"}");
    let out = run_fetch(
        &home,
        &["--note", "https://www.xiaohongshu.com/explore/68abc123?xsec_token=ABxyz"],
        Some(&mock.base_url),
    );
    assert_eq!(out.status.code(), Some(3), "stderr={}", String::from_utf8_lossy(&out.stderr));
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(count_feed_posts(&mock), 1);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn fetch_note_multi_first_note_risk_stops_before_second_note() {
    let home = tmp_home("risk-multi");
    write_valid_cookies(&home);
    let mock = spawn_mock_with_feed("461 Precondition Required", "", "{\"success\":false}");
    let u1 = "https://www.xiaohongshu.com/explore/68abc123?xsec_token=T1";
    let u2 = "https://www.xiaohongshu.com/explore/68abc124?xsec_token=T2";
    let out = run_fetch(&home, &["--note", u1, "--note", u2], Some(&mock.base_url));
    assert_eq!(out.status.code(), Some(5), "stderr={}", String::from_utf8_lossy(&out.stderr));
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(count_feed_posts(&mock), 1, "第 1 篇风控后第 2 篇绝不请求");
    let _ = std::fs::remove_dir_all(&home);
}

fn write_valid_cookies(home: &Path) {
    std::fs::write(
        home.join("bin").join("cookies.json"),
        r#"{"cookies":[{"name":"a1","value":"mock-a1"},{"name":"webBuild","value":"6.32.2"},{"name":"gid","value":"g1"},{"name":"web_session","value":"mock-ws"}]}"#,
    )
    .unwrap();
}

#[test]
fn fetch_note_with_url_token_fetches_detail_and_first_page_comments_only() {
    let home = tmp_home("e2e-comments");
    write_valid_cookies(&home);
    let mock = spawn_routed_mock();
    let out_dir = home.join("out-single");
    let url = "https://www.xiaohongshu.com/explore/68abc123?xsec_token=ABxyz&xsec_source=pc_search";
    let out = run_fetch(
        &home,
        &["--note", url, "--comments", "--out", out_dir.to_str().unwrap()],
        Some(&mock.base_url),
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stdout={stdout} stderr={stderr}");
    assert!(stdout.contains("Mock 标题"), "stdout 应含精简摘要: {stdout}");
    assert!(out_dir.join("note.json").is_file(), "应写 note.json 到指定 --out");
    assert!(out_dir.join("笔记.md").is_file(), "应写 笔记.md 到指定 --out");
    let md = std::fs::read_to_string(out_dir.join("笔记.md")).unwrap();
    assert!(md.contains("Mock 标题") && md.contains("一级评论甲"), "md 应含标题和评论: {md}");
    let reqs = mock.requests.lock().unwrap();
    let comment_reqs: Vec<_> = reqs.iter().filter(|(_, p)| p.starts_with("/api/sns/web/v2/comment/page")).collect();
    assert_eq!(comment_reqs.len(), 1, "评论只能请求第一页 1 次: {reqs:?}");
    assert!(comment_reqs[0].1.contains("cursor="), "cursor 应为空: {}", comment_reqs[0].1);
    assert!(!comment_reqs[0].1.contains("cursor=next"), "不得翻下一页");
    assert!(
        !reqs.iter().any(|(_, p)| p.starts_with("/api/sns/web/v2/comment/sub/page")),
        "不得挖楼中楼: {reqs:?}"
    );
    // URL 直读成功后顺手更新 token 索引
    assert_eq!(xhs_cli::token_index::lookup_token(&home, "68abc123").as_deref(), Some("ABxyz"));
    drop(reqs);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn fetch_note_bare_id_uses_indexed_token() {
    let home = tmp_home("e2e-index");
    write_valid_cookies(&home);
    let row = xhs_cli::api::SearchRow {
        id: "68abc1234567890abcdef123456".into(),
        share: "IndexedTok999".into(),
        title: "t".into(),
        user: String::new(),
        r#type: "normal".into(),
        liked: 0,
        collected: 0,
        comments: 0,
        images: 0,
    };
    save_search_tokens(&home, &[row]).unwrap();
    let mock = spawn_routed_mock();
    let out_dir = home.join("out-indexed");
    let out = run_fetch(
        &home,
        &["--note", "68abc1234567890abcdef123456", "--out", out_dir.to_str().unwrap()],
        Some(&mock.base_url),
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stdout={stdout} stderr={stderr}");
    let reqs = mock.requests.lock().unwrap();
    let feed_req = reqs.iter().find(|(_, p)| p.starts_with("/api/sns/web/v1/feed")).expect("应有 feed 请求");
    assert!(feed_req.1.contains("IndexedTok999"), "feed 请求应使用索引里的 xsec_token: {}", feed_req.1);
    let _ = std::fs::remove_dir_all(&home);
}
