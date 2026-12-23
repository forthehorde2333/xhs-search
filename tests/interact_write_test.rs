//! 甲阶段互动写命令子进程测试：dry-run 零网络、表单契约与风控退出码。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::process::Command;

struct MockServer {
    port: u16,
    requests: Arc<Mutex<Vec<(String, String)>>>,
}

fn spawn_mock(status_line: &str, extra_headers: &str, body: &str) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let rec = Arc::clone(&requests);
    let sl0 = status_line.to_string();
    let eh0 = extra_headers.to_string();
    let bd0 = body.to_string();
    thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        let mut count = 0;
        while std::time::Instant::now() < deadline {
            let sl = sl0.clone();
            let eh = eh0.clone();
            let bd = bd0.clone();
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).ok();
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let mut expected: Option<usize> = None;
                    loop {
                        match stream.read(&mut tmp) {
                            Ok(0) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&tmp[..n]);
                                let s = String::from_utf8_lossy(&buf);
                                if let Some(pos) = s.find("\r\n\r\n") {
                                    if expected.is_none() {
                                        expected = s.lines().find_map(|l| {
                                            let l2 = l.to_ascii_lowercase();
                                            l2.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())
                                        }).map(|cl| pos + 4 + cl);
                                    }
                                    if let Some(ex) = expected {
                                        if buf.len() >= ex { break; }
                                    } else { break; }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    let path = text.lines().next().unwrap_or("").to_string();
                    let b = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
                    let is_me = path.contains("/user/me");
                    if !is_me { rec.lock().unwrap().push((path.clone(), b.clone())); }
                    let (sl2, eh2, bd2) = if is_me {
                        ("200 OK".to_string(), "".to_string(), r#"{"code":0,"success":true,"data":{"user_id":"u-test-123"}}"#.to_string())
                    } else {
                        (sl.clone(), eh.clone(), bd.clone())
                    };
                    let resp = format!("HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{}\r\n{}", sl2, bd2.len(), eh2, bd2);
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(std::time::Duration::from_millis(30));
                }
                Err(_) => break,
            }
        }
    });
    thread::sleep(std::time::Duration::from_millis(40));
    MockServer { port, requests }
}


fn run_bin(args: &[&str], mock_port: u16) -> (i32, String, String) {
    let tmp = std::env::temp_dir().join(format!("xhs-int-test-{}-{}", std::process::id(), mock_port));
    std::fs::create_dir_all(&tmp).ok();
    // 写一份最小合法 cookie 供 --yes 路径使用
    let bin_dir = tmp.join("bin");
    std::fs::create_dir_all(&bin_dir).ok();
    std::fs::write(
        bin_dir.join("cookies.json"),
        r###"{"cookies":[{"name":"a1","value":"1a2b3c4d5e6f78901234567890abcdef12345678-1780000000-012345678901234567890123"},{"name":"gid","value":"d0000000000testgid000000000000000000000000"},{"name":"web_session","value":"mock_ws_123"},{"name":"webBuild","value":"6.47.2"}]}"###
    ).ok();;
    let out = Command::new(env!("CARGO_BIN_EXE_xhs-search"))
        .args(args)
        .env("XHS_HOME", &tmp)
        .env("XHS_EDITH_BASE_URL_OVERRIDE", format!("http://127.0.0.1:{}", mock_port))
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn all_write_commands_dry_run_have_zero_network_and_exit_0() {
    let mock = spawn_mock("200 OK", "", r#"{"code":0}"#);
    let note = "6500000000000000ff00a1b2";
    let cases: Vec<Vec<&str>> = vec![
        vec!["comment", note, "--text", "写得不错", "--json"],
        vec!["comment", note, "--text", "回复一下", "--reply", "c111"],
        vec!["delete-comment", note, "c123"],
        vec!["like", note],
        vec!["like", note, "--undo"],
        vec!["fav", note],
        vec!["fav", note, "--undo"],
        vec!["like-comment", note, "c123"],
        vec!["like-comment", note, "c123", "--undo"],
    ];
    for args in cases {
        let (code, stdout, stderr) = run_bin(&args, mock.port);
        assert_eq!(code, 0, "args={args:?} stderr={stderr}");
        let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|e| panic!("args={args:?} non-json stdout={stdout} e={e}"));
        assert_eq!(v["dry_run"], true, "args={args:?} stdout={stdout}");
        assert_eq!(v["ok"], true);
        assert!(v.get("preview").is_some(), "preview missing: {v}");
    }
    assert_eq!(mock.requests.lock().unwrap().len(), 0, "dry-run must send zero network requests");
}

#[test]
fn write_arguments_invalid_exit_2() {
    let mock = spawn_mock("200 OK", "", r#"{"code":0}"#);
    for args in [
        vec!["comment", "abc123"], // 缺 --text
        vec!["comment", "abc123", "--text", "   "], // 全空白
        vec!["like"],
    ] {
        let (code, _, _) = run_bin(&args, mock.port);
        assert_eq!(code, 2, "expected exit 2 for {args:?}");
    }
}

#[test]
fn comment_and_like_yes_send_expected_payloads() {
    let note = "6500000000000000ff00a1b2";
    {
        let m = spawn_mock("200 OK", "", r#"{"code":0,"success":true,"data":{}}"#);
        let (c, so, se) = run_bin(&["comment", note, "--text", "不错 a+b", "--json", "--yes"], m.port);
        thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(c, 0, "so={so} se={se}");
        let reqs = m.requests.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].0.contains("/api/sns/web/v1/comment/post"), "{}", reqs[0].0);
        let body: serde_json::Value = serde_json::from_str(&reqs[0].1).unwrap();
        assert_eq!(body["note_id"], note);
        assert_eq!(body["content"], "不错 a+b");
        assert!(body.get("target_comment_id").is_none());
    }
    {
        let m = spawn_mock("200 OK", "", r#"{"code":0,"success":true}"#);
        let (c, _, _) = run_bin(&["like", note, "--yes"], m.port);
        thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(c, 0);
        let reqs = m.requests.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].0.contains("/api/sns/web/v1/note/like"));
        let body: serde_json::Value = serde_json::from_str(&reqs[0].1).unwrap();
        assert_eq!(body["note_oid"], note);
    }
    {
        let m = spawn_mock("200 OK", "", r#"{"code":0,"success":true}"#);
        let (c, _, _) = run_bin(&["like-comment", note, "c999", "--undo", "--yes"], m.port);
        thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(c, 0);
        let reqs = m.requests.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].0.contains("/api/sns/web/v1/comment/dislike"));
        let body: serde_json::Value = serde_json::from_str(&reqs[0].1).unwrap();
        assert_eq!(body["comment_id"], "c999");
    }
}

#[test]
fn captcha_461_and_471_exit_5_without_retry_and_expired_exit_3() {
    let note = "6500000000000000ff00a1b2";
    for st in ["461 Unauthorized", "471 Login required"] {
        let m = spawn_mock(st, "Verifytype: 1\r\nVerifyuuid: vt-1\r\n", r#"{"code":300015}"#);
        let (c, _, _) = run_bin(&["fav", note, "--yes"], m.port);
        thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(c, 5, "expected exit 5 for {st}");
        assert_eq!(m.requests.lock().unwrap().len(), 1, "write must not auto-retry");
    }
    let m = spawn_mock("200 OK", "", r#"{"code":-100,"msg":"not login"}"#);
    let (c, _, _) = run_bin(&["like", note, "--yes"], m.port);
    assert_eq!(c, 3);
    let m2 = spawn_mock("200 OK", "", r#"{"code":300012}"#);
    let (c2, _, _) = run_bin(&["like", note, "--yes"], m2.port);
    assert_eq!(c2, 5);
}