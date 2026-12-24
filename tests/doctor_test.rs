//! Task 2: doctor 只读体检命令测试（通过子进程隔离 XHS_HOME / 环境变量）。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}};
use std::time::Duration;

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xhs-doctor-test-{}-{tag}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    dir
}

fn write_cookies(home: &Path, json: &str) {
    std::fs::write(home.join("bin").join("cookies.json"), json).unwrap();
}

fn run_doctor(home: &Path, extra_args: &[&str], extra_env: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xhs-cli"));
    cmd.arg("doctor").args(extra_args);
    cmd.env("XHS_HOME", home);
    // 避免外部环境里的 override 干扰本地默认零网络测试。
    cmd.env_remove("XHS_EDITH_BASE_URL_OVERRIDE");
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.output().expect("run xhs-cli doctor")
}

#[test]
fn doctor_reports_missing_gid_without_leaking_cookie_values() {
    let home = tmp_home("no-gid");
    write_cookies(&home, r#"{"cookies":[{"name":"a1","value":"secret-a1-value-999"},{"name":"web_session","value":"secret-ws-888"}]}"#);
    let out = run_doctor(&home, &["--json"], &[]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert_eq!(out.status.code(), Some(0), "stdout={stdout} stderr={stderr}");
    assert!(!stdout.contains("secret-a1-value-999"), "stdout 泄漏 a1: {stdout}");
    assert!(!stdout.contains("secret-ws-888"), "stdout 泄漏 web_session: {stdout}");
    assert!(!stderr.contains("secret-a1-value-999") && !stderr.contains("secret-ws-888"), "stderr 泄漏 cookie");
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("valid json");
    assert_eq!(v["ok"], true);
    assert_eq!(v["has_a1"], true);
    assert_eq!(v["has_web_session"], true);
    assert_eq!(v["has_gid"], false);
    assert_eq!(v["fingerprint_ready"], false);
    assert_eq!(v["home_writable"], true);
    assert_eq!(v["cookie_file_exists"], true);
    assert_eq!(v["cookie_readable"], true);
    assert_eq!(v["cookie_count"], 2);
    assert!(v["network"].is_null());
    assert_eq!(v["version"].as_str(), Some(env!("CARGO_PKG_VERSION")));
    let warnings = v["warnings"].as_array().expect("warnings array");
    assert!(warnings.iter().any(|w| w.as_str().unwrap_or("").contains("mns0301")), "warnings 应提及 mns0301: {warnings:?}");
    assert_no_probe_leftover(&home);
    let _ = std::fs::remove_dir_all(&home);
}

fn assert_no_probe_leftover(home: &Path) {
    for entry in std::fs::read_dir(home).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().to_string();
        assert!(!name.starts_with(".doctor-probe"), "残留探测文件: {name}");
    }
}

#[test]
fn doctor_missing_a1_exits_1() {
    let home = tmp_home("no-a1");
    write_cookies(&home, r#"{"cookies":[{"name":"gid","value":"secret-gid-value-777"}]}"#);
    let out = run_doctor(&home, &["--json"], &[]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(1), "stdout={stdout}");
    assert!(!stdout.contains("secret-gid-value-777"));
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("valid json");
    assert_eq!(v["ok"], false);
    assert_eq!(v["has_a1"], false);
    assert_eq!(v["has_gid"], true);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn doctor_default_sends_zero_network_requests() {
    let home = tmp_home("zero-net");
    write_cookies(&home, r#"{"cookies":[{"name":"a1","value":"secret-a1-value-999"},{"name":"gid","value":"g-1"},{"name":"web_session","value":"ws-1"}]}"#);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_bg = hits.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = stop.clone();
    let handle = std::thread::spawn(move || {
        while !stop_bg.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok(_) => { hits_bg.fetch_add(1, Ordering::SeqCst); }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => break,
            }
        }
    });
    let url = format!("http://{addr}");
    let out = run_doctor(&home, &["--json"], &[("XHS_EDITH_BASE_URL_OVERRIDE", &url)]);
    std::thread::sleep(Duration::from_millis(200));
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(hits.load(Ordering::SeqCst), 0, "默认 doctor 不得发起任何网络连接");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn doctor_text_mode_and_corrupt_cookie_file() {
    let home = tmp_home("text-and-bad");
    write_cookies(&home, r#"{"cookies":[{"name":"a1","value":"secret-a1-value-999"}]}"#);
    let out = run_doctor(&home, &[], &[]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(0), "text stdout={stdout}");
    assert!(stdout.contains("mns0301"), "人类可读模式应输出缺 gid 警告: {stdout}");
    assert!(!stdout.contains("secret-a1-value-999"), "文本模式泄漏 cookie: {stdout}");

    write_cookies(&home, "{broken-json secret-corrupt-value-555");
    let out2 = run_doctor(&home, &["--json"], &[]);
    let stdout2 = String::from_utf8_lossy(&out2.stdout).to_string();
    assert_eq!(out2.status.code(), Some(1));
    assert!(!stdout2.contains("secret-corrupt-value-555"), "损坏文件内容不得泄漏: {stdout2}");
    let v: serde_json::Value = serde_json::from_str(&stdout2).unwrap();
    assert_eq!(v["cookie_file_exists"], true);
    assert_eq!(v["cookie_readable"], false);
    assert_eq!(v["ok"], false);

    std::fs::remove_file(home.join("bin").join("cookies.json")).unwrap();
    let out3 = run_doctor(&home, &["--json"], &[]);
    assert_eq!(out3.status.code(), Some(1));
    let v3: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&out3.stdout)).unwrap();
    assert_eq!(v3["cookie_file_exists"], false);
    assert_eq!(v3["cookie_readable"], false);
    let _ = std::fs::remove_dir_all(&home);
}

struct MockGuard {
    pub url: String,
    pub reqs: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for MockGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn spawn_user_me_mock(body: &str) -> MockGuard {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let reqs = Arc::new(Mutex::new(Vec::new()));
    let reqs_bg = reqs.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = stop.clone();
    let body = body.to_string();
    let handle = std::thread::spawn(move || {
        while !stop_bg.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    let mut buf = [0u8; 4096];
                    if let Ok(n) = stream.read(&mut buf) {
                        reqs_bg.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).to_string());
                    }
                    let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => break,
            }
        }
    });
    MockGuard { url: format!("http://{addr}"), reqs, stop, handle: Some(handle) }
}

#[test]
fn doctor_check_network_maps_exit_codes_and_never_leaks() {
    let home = tmp_home("net-probe");
    write_cookies(&home, r#"{"cookies":[{"name":"a1","value":"secret-a1-value-999"},{"name":"gid","value":"g-1"}]}"#);
    let m_bad = spawn_user_me_mock(r#"{"code":-100,"success":false,"msg":"echo-secret-a1-value-999-server-msg"}"#);
    let out_bad = run_doctor(&home, &["--check-network", "--json"], &[("XHS_EDITH_BASE_URL_OVERRIDE", &m_bad.url)]);
    let stdout_bad = String::from_utf8_lossy(&out_bad.stdout).to_string();
    assert_eq!(out_bad.status.code(), Some(3), "stdout={stdout_bad}");
    assert!(!stdout_bad.contains("secret-a1-value-999"), "网络 msg 不得回显服务端或 cookie 内容: {stdout_bad}");
    assert!(!stdout_bad.contains("server-msg"), "网络 msg 不得透传服务端 msg 原文: {stdout_bad}");
    let vb: serde_json::Value = serde_json::from_str(&stdout_bad).unwrap();
    assert_eq!(vb["network"]["ok"], false);
    assert_eq!(vb["network"]["exit_code"], 3);
    assert!(vb["network"]["msg"].as_str().unwrap_or("").contains("登录已过期"));
    assert_eq!(m_bad.reqs.lock().unwrap().len(), 1, "失败探针请求计数应恰为 1");
    assert!(m_bad.reqs.lock().unwrap()[0].starts_with("GET /api/sns/web/v2/user/me"));
    drop(m_bad);

    let m_ok = spawn_user_me_mock(r#"{"code":0,"success":true,"data":{"user_id":"test-uid-1"}}"#);
    let out_ok = run_doctor(&home, &["--check-network", "--json"], &[("XHS_EDITH_BASE_URL_OVERRIDE", &m_ok.url)]);
    let stdout_ok = String::from_utf8_lossy(&out_ok.stdout).to_string();
    assert_eq!(out_ok.status.code(), Some(0), "stdout={stdout_ok}");
    let vo: serde_json::Value = serde_json::from_str(&stdout_ok).unwrap();
    assert_eq!(vo["network"]["ok"], true);
    assert_eq!(vo["network"]["exit_code"], 0);
    assert_eq!(m_ok.reqs.lock().unwrap().len(), 1, "成功探针请求计数应恰为 1");
    assert!(m_ok.reqs.lock().unwrap()[0].starts_with("GET /api/sns/web/v2/user/me"));
    drop(m_ok);
    assert_no_probe_leftover(&home);
    let _ = std::fs::remove_dir_all(&home);
}
