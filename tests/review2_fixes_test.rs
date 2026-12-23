use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn temp_home(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("xhs_rev2_{}_{}_{}", tag, std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(d.join("bin")).unwrap();
    std::fs::write(d.join("bin/cookies.json"), r#"{"cookies":[{"name":"a1","value":"test_a1_value"},{"name":"web_session","value":"orig_session"},{"name":"gid","value":"test_gid_123"}]}"#).unwrap();
    d
}

fn start_server(status: u16, body: &'static str, hit_count: Arc<AtomicUsize>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    hit_count.fetch_add(1, Ordering::SeqCst);
                    stream.set_nonblocking(false).ok();
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf);
                    let resp = format!("HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
    });
    format!("http://{}", addr)
}

#[test]
fn write_bootstrap_461_returns_exit_code_5_for_like_and_post() {
    let home = temp_home("461");
    let hits = Arc::new(AtomicUsize::new(0));
    let base = start_server(461, r#"{"code":300012,"msg":"verify required"}"#, hits.clone());
    let exe = env!("CARGO_BIN_EXE_xhs-cli");
    let img = home.join("p.png");
    std::fs::write(&img, b"\x89PNG\r\n\x1a\n").unwrap();

    for args in [
        vec!["like", "68f00000000000000c001111", "--yes"],
        vec!["post", "--title", "测试标题", "--text", "正文", "--img", img.to_str().unwrap(), "--yes"],
    ] {
        let out = Command::new(exe)
            .args(&args)
            .env("XHS_HOME", &home)
            .env("XHS_EDITH_BASE_URL_OVERRIDE", &base)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(5), "args={:?} stdout={} stderr={}", args, stdout, String::from_utf8_lossy(&out.stderr));
    }
    assert!(hits.load(Ordering::SeqCst) >= 2, "user/me 至少被调用 2 次，实际 {}", hits.load(Ordering::SeqCst));
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn import_cookie_merges_instead_of_dropping_existing_session() {
    let home = temp_home("imp");
    let exe = env!("CARGO_BIN_EXE_xhs-cli");
    let out = Command::new(exe)
        .args(["login", "import-cookie", "a1=new_a1; extra_ck=v2"])
        .env("XHS_HOME", &home)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stdout={}", String::from_utf8_lossy(&out.stdout));
    let text = std::fs::read_to_string(home.join("bin/cookies.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let arr = v.get("cookies").and_then(|c| c.as_array()).unwrap();
    let find = |name: &str| arr.iter().find(|x| x.get("name").and_then(|n| n.as_str()) == Some(name)).and_then(|x| x.get("value").and_then(|s| s.as_str())).map(|s| s.to_string());
    assert_eq!(find("a1").as_deref(), Some("new_a1"));
    assert_eq!(find("web_session").as_deref(), Some("orig_session"), "导入部分 cookie 不得冲掉已有 web_session");
    assert_eq!(find("extra_ck").as_deref(), Some("v2"));
    std::fs::remove_dir_all(&home).ok();
}
