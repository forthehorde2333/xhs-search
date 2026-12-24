//! Task 1: get_creator_api_typed / put_api_typed 行为测试（离线 mock + env 串行锁）。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use xhs_cli::error::{ErrorKind, exit_code_of};
use xhs_cli::http::{get_creator_api_typed, put_api_typed};
use xhs_cli::session::{Session, build_session};

// 串行化所有读写 XHS_EDITH_BASE_URL_OVERRIDE 的测试，避免并行测试互相踩环境变量。
static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct EnvGuard;
impl Drop for EnvGuard {
    fn drop(&mut self) {
        // SAFETY: 调用方持有 ENV_LOCK，无并发读改写。
        unsafe { std::env::remove_var("XHS_EDITH_BASE_URL_OVERRIDE") };
    }
}

fn set_base_url_override(url: &str) -> EnvGuard {
    // SAFETY: 调用方持有 ENV_LOCK，无并发读改写。
    unsafe { std::env::set_var("XHS_EDITH_BASE_URL_OVERRIDE", url) };
    EnvGuard
}

struct MockServer {
    pub base_url: String,
    pub requests: Arc<Mutex<Vec<String>>>,
}

fn spawn_mock(status_line: &str, extra_headers: &str, body: &str) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let base_url = format!("http://127.0.0.1:{port}");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let ev = requests.clone();
    let status_line = status_line.to_string();
    let extra_headers = extra_headers.to_string();
    let body = body.to_string();
    thread::spawn(move || {
        let started = std::time::Instant::now();
        loop {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    let mut raw: Vec<u8> = Vec::new();
                    let mut buf = [0u8; 4096];
                    loop {
                        match stream.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                raw.extend_from_slice(&buf[..n]);
                                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                                    let mut cl = 0usize;
                                    let header_text = String::from_utf8_lossy(&raw[..pos]);
                                    for line in header_text.lines() {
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
                    ev.lock().unwrap().push(text);
                    let resp = format!(
                        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra_headers}\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if started.elapsed() > Duration::from_secs(20) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    MockServer { base_url, requests }
}

fn make_session(tag: &str) -> (Session, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "xhs-http-creator-{}-{tag}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(
        dir.join("bin").join("cookies.json"),
        r#"{"cookies":[{"name":"a1","value":"test-a1"},{"name":"gid","value":"test-gid"}]}"#,
    )
    .unwrap();
    let s = build_session(Some(dir.to_str().unwrap())).expect("build_session");
    assert!(s.fingerprint_ready);
    (s, dir)
}

fn raw_header_values(req: &str, name: &str) -> Vec<String> {
    let head = req.split("\r\n\r\n").next().unwrap_or("");
    head.lines()
        .skip(1)
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            if k.eq_ignore_ascii_case(name) { Some(v.trim().to_string()) } else { None }
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn put_once_sends_put_with_creator_headers_and_body() {
    let _lock = ENV_LOCK.lock().await;
    let m = spawn_mock("200 OK", "", r#"{"code":0,"success":true,"data":{}}"#);
    let _g = set_base_url_override(&m.base_url);
    let (mut s, dir) = make_session("put-ok");
    let v = put_api_typed(&mut s, "/web_api/sns/capa/postgw/note/update", "{\"common\":{\"note_id\":\"n1\"}}")
        .await
        .expect("put ok");
    assert_eq!(v["code"], 0);
    let reqs = m.requests.lock().unwrap();
    assert_eq!(reqs.len(), 1, "PUT 总数应恰为 1: {reqs:?}");
    let r0 = &reqs[0];
    assert!(r0.starts_with("PUT /web_api/sns/capa/postgw/note/update HTTP/1.1"), "请求行不符: {}", r0.lines().next().unwrap_or(""));
    assert!(raw_header_values(r0, "origin").iter().any(|v| v == "https://creator.xiaohongshu.com"), "缺 creator origin");
    assert!(raw_header_values(r0, "referer").iter().any(|v| v.starts_with("https://creator.xiaohongshu.com")), "缺 creator referer");
    assert!(r0.contains("\"note_id\":\"n1\""), "body 不符");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn put_461_returns_risk_blocked_and_never_retries() {
    let _lock = ENV_LOCK.lock().await;
    // 1) HTTP 461 且 body 非 JSON，带 verifytype: 60
    let m = spawn_mock("461 Unauthorized", "verifytype: 60\r\nverifyuuid: vu-1\r\n", "risk");
    let _g = set_base_url_override(&m.base_url);
    let (mut s, dir) = make_session("put-461");
    let err = put_api_typed(&mut s, "/web_api/sns/capa/postgw/note/update", "{}").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::RiskBlocked);
    assert_eq!(exit_code_of(&err), 5);
    assert_eq!(err.verify_type.as_deref(), Some("60"));
    assert_eq!(err.verify_uuid.as_deref(), Some("vu-1"));
    assert_eq!(m.requests.lock().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);

    // 2) HTTP 200 但 body 是 code=300012 风控 JSON
    let m2 = spawn_mock("200 OK", "", r#"{"success":false,"code":300012,"msg":"risk"}"#);
    let _g2 = set_base_url_override(&m2.base_url);
    let err2 = put_api_typed(&mut s, "/web_api/sns/capa/postgw/note/update", "{}").await.unwrap_err();
    assert_eq!(err2.kind, ErrorKind::RiskBlocked);
    assert_eq!(exit_code_of(&err2), 5);
    assert_eq!(m2.requests.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_creator_uses_creator_origin_and_single_request() {
    let _lock = ENV_LOCK.lock().await;
    let m = spawn_mock("200 OK", "", r#"{"code":0,"success":true,"data":{"id":"n1"}}"#);
    let _g = set_base_url_override(&m.base_url);
    let (mut s, dir) = make_session("get-ok");
    let v = get_creator_api_typed(&mut s, "/web_api/sns/capa/postgw/note/detail?note_id=n1")
        .await
        .expect("get ok");
    assert_eq!(v["data"]["id"], "n1");
    let reqs = m.requests.lock().unwrap();
    assert_eq!(reqs.len(), 1);
    let r0 = &reqs[0];
    assert!(r0.starts_with("GET /web_api/sns/capa/postgw/note/detail?note_id=n1 HTTP/1.1"), "请求行不符: {}", r0.lines().next().unwrap_or(""));
    assert!(raw_header_values(r0, "origin").iter().any(|v| v == "https://creator.xiaohongshu.com"));
    assert!(raw_header_values(r0, "referer").iter().any(|v| v.starts_with("https://creator.xiaohongshu.com")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn put_2xx_non_json_returns_uncertain_put_without_retry() {
    let _lock = ENV_LOCK.lock().await;
    let m = spawn_mock("200 OK", "", "<html>not json</html>");
    let _g = set_base_url_override(&m.base_url);
    let (mut s, dir) = make_session("put-nonjson");
    let err = put_api_typed(&mut s, "/web_api/sns/capa/postgw/note/update", "{}").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Business);
    assert!(err.message.starts_with("UNCERTAIN_PUT: "), "message 未带 UNCERTAIN_PUT 前缀: {}", err.message);
    assert_eq!(m.requests.lock().unwrap().len(), 1, "PUT 绝不重试");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn put_network_error_returns_uncertain_put() {
    let _lock = ENV_LOCK.lock().await;
    // 绑定后立即释放端口，获得一个几乎确定已关闭的本地端口。
    let closed_port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let _g = set_base_url_override(&format!("http://127.0.0.1:{closed_port}"));
    let (mut s, dir) = make_session("put-neterr");
    let err = put_api_typed(&mut s, "/web_api/sns/capa/postgw/note/update", "{}").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Business);
    assert!(err.message.starts_with("UNCERTAIN_PUT: "), "message 未带 UNCERTAIN_PUT 前缀: {}", err.message);
    assert!(!err.message.contains("test-a1"), "错误消息不得泄漏 cookie");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn put_risk_code_300012_on_http_200_is_risk_blocked_and_merges_set_cookie() {
    let _lock = ENV_LOCK.lock().await;
    let m = spawn_mock(
        "200 OK",
        "Set-Cookie: a1=updated-cookie-value; Path=/\r\n",
        r#"{"success":false,"code":300012,"msg":"risk"}"#,
    );
    let _g = set_base_url_override(&m.base_url);
    let (mut s, dir) = make_session("put-risk-cookie");
    let err = put_api_typed(&mut s, "/web_api/sns/capa/postgw/note/update", "{}")
        .await
        .expect_err("code=300012 should fail");
    assert_eq!(err.kind, ErrorKind::RiskBlocked);
    assert_eq!(exit_code_of(&err), 5);
    assert!(!err.message.starts_with("UNCERTAIN_PUT"), "业务风控不得加 UNCERTAIN_PUT 前缀: {}", err.message);
    assert_eq!(m.requests.lock().unwrap().len(), 1, "PUT 绝不重试");
    let header = xhs_cli::config::cookie_header(&s.cookies);
    assert!(header.split("; ").any(|kv| kv == "a1=updated-cookie-value"), "Set-Cookie 应更新 session 的 a1");
    assert!(!header.split("; ").any(|kv| kv == "a1=test-a1"), "旧的 a1 不应残留");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn put_5xx_json_body_gets_uncertain_prefix() {
    let _lock = ENV_LOCK.lock().await;
    // 502 且响应体是合法 JSON（success:false + msg）时，classify_response 返回的 message 不含 "HTTP 5" 前缀；
    // 仍必须打上 UNCERTAIN_PUT: 前缀，避免被当成普通失败诱导重发 PUT。
    let mock = spawn_mock(
        "502 Bad Gateway",
        "Content-Type: application/json\r\n",
        r#"{"success":false,"code":1,"msg":"gateway timeout upstream"}"#,
    );
    let _guard = set_base_url_override(&mock.base_url);
    let (mut s, dir) = make_session("5xx-json");
    let err = put_api_typed(&mut s, "/web_api/sns/capa/postgw/note/update", "{\"common\":{}}")
        .await
        .expect_err("502 should error");
    assert_eq!(err.kind, ErrorKind::Business);
    assert!(err.message.starts_with("UNCERTAIN_PUT: "), "message={}", err.message);
    assert_eq!(mock.requests.lock().unwrap().len(), 1, "PUT 必须只发一次");
    let _ = std::fs::remove_dir_all(&dir);
}
