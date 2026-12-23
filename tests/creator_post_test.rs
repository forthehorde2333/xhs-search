use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

use xhs_search::creator::{creator_rap_fingerprint, build_post_payload};

fn sample_png(path: &std::path::Path) {
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R'];
    png.extend_from_slice(&800u32.to_be_bytes());
    png.extend_from_slice(&600u32.to_be_bytes());
    std::fs::write(path, &png).unwrap();
}

struct FakeBackend {
    port: u16,
    events: Arc<Mutex<Vec<String>>>,
}

fn spawn_backend(upload_fails_second: bool, post_status: &str, post_body: &str) -> FakeBackend {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let ev = Arc::clone(&events);
    let pst = post_status.to_string();
    let pbd = post_body.to_string();
    thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            let (mut stream, _) = match listener.accept() {
                Ok(s) => s,
                Err(_) => { thread::sleep(std::time::Duration::from_millis(20)); continue; }
            };
            stream.set_nonblocking(false).ok();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(3))).ok();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 8192];
            loop {
                match stream.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.extend_from_slice(&tmp[..n]);
                        let s = String::from_utf8_lossy(&buf);
                        if let Some(pos) = s.find("\r\n\r\n") {
                            let cl = s.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                            if buf.len() >= pos + 4 + cl { break; }
                        }
                    }
                    Err(_) => break,
                }
            }
            let text = String::from_utf8_lossy(&buf).into_owned();
            let first = text.lines().next().unwrap_or("").to_string();
            let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
            let body_str = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
            if path.contains("/user/me") {
                ev.lock().unwrap().push("GET user/me".to_string());
                respond(&mut stream, "200 OK", r#"{"code":0,"success":true,"data":{"user_id":"u-test"}}"#);
                continue;
            }
            if path.contains("search/topic") {
                ev.lock().unwrap().push("POST topic".to_string());
                respond(&mut stream, "200 OK", r#"{"code":0,"success":true,"data":{"result":[{"id":"t100","name":"测试话题"}]}}"#);
                continue;
            }
            if path.contains("upload/creator/permit") {
                ev.lock().unwrap().push("GET permit".to_string());
                respond(&mut stream, "200 OK", r#"{"code":0,"data":{"uploadTempPermits":[{"uploadAddr":"ros-upload.xiaohongshu.com","fileIds":["spectrum/fakefile1"],"expireTime":1780003600,"token":"tok"}]}}"#);
                continue;
            }
            if path.starts_with("/spectrum/") {
                let n = {
                    let mut g = ev.lock().unwrap();
                    g.push("PUT image".to_string());
                    g.iter().filter(|x| *x == "PUT image").count()
                };
                if upload_fails_second && n >= 2 {
                    respond(&mut stream, "500 Internal Server Error", "upload failed");
                } else {
                    respond(&mut stream, "200 OK", "{\"ok\":true}");
                }
                continue;
            }
            if path.contains("/web_api/sns/v2/note") {
                let has_rap = text.to_ascii_lowercase().contains("x-rap-param:");
                ev.lock().unwrap().push(format!("POST note rap={has_rap} body={body_str}"));
                respond(&mut stream, &pst, &pbd);
                continue;
            }
            respond(&mut stream, "200 OK", r#"{"code":0}"#);
        }
    });
    thread::sleep(std::time::Duration::from_millis(50));
    FakeBackend { port, events }
}

fn respond(stream: &mut std::net::TcpStream, status: &str, body: &str) {
    let r = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.as_bytes().len());
    let _ = stream.write_all(r.as_bytes());
    let _ = stream.flush();
}

fn run_post(args: &[&str], port: u16) -> (i32, String) {
    let tmp = std::env::temp_dir().join(format!("xhs-post-h-{}", port));
    std::fs::create_dir_all(tmp.join("bin")).ok();
    std::fs::write(
        tmp.join("bin/cookies.json"),
        r#"{"cookies":[{"name":"a1","value":"1a2b3c4d5e6f78901234567890abcdef12345678-1780000000-012345678901234567890123"},{"name":"gid","value":"d0000000000testgid000000000000000000000000"},{"name":"web_session","value":"mock_ws_1"}]}"#,
    ).ok();
    let base = format!("http://127.0.0.1:{}", port);
    let out = Command::new(env!("CARGO_BIN_EXE_xhs-search"))
        .args(args)
        .env("XHS_HOME", &tmp)
        .env("XHS_EDITH_BASE_URL_OVERRIDE", &base)
        .env("XHS_ROS_BASE_URL_OVERRIDE", base)
        .output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned())
}

#[test]
fn creator_rap_fingerprint_is_436_bytes() {
    assert_eq!(creator_rap_fingerprint().len(), 436);
}

#[test]
fn post_validation_errors_exit_2() {
    let tmp = std::env::temp_dir().join(format!("xhs-post-v-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok();
    let img = tmp.join("v.png");
    sample_png(&img);
    let img_s = img.to_str().unwrap();
    let long_title = "长".repeat(21);
    let long_text = "字".repeat(1001);
    for args in [
        vec!["post", "--title", "标题", "--text", "正文"], // 无图
        vec!["post", "--title", long_title.as_str(), "--text", "正文", "--img", img_s],
        vec!["post", "--title", "标题", "--text", long_text.as_str(), "--img", img_s],
        vec!["post", "--title", "   ", "--text", "正文", "--img", img_s],
    ] {
        let (c, so) = run_post(&args, 1);
        assert_eq!(c, 2, "expected exit 2 for {args:?}, so={so}");
    }
}

#[test]
fn post_dry_run_zero_network_and_build_payload_shape() {
    let tmp = std::env::temp_dir().join(format!("xhs-post-d-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok();
    let img = tmp.join("d.png");
    sample_png(&img);
    let img_s = img.to_str().unwrap();
    let (c, so) = run_post(&["post", "--title", "测试标题", "--text", "测试正文", "--img", img_s, "--topic", "穿搭", "--private"], 1);
    assert_eq!(c, 0, "so={so}");
    let v: serde_json::Value = serde_json::from_str(so.trim()).unwrap();
    assert_eq!(v["dry_run"], true);
    assert_eq!(v["privacy_type"], 1);

    let imgs = vec![("fid1".to_string(), 800u32, 600u32, "image/png".to_string(), 2048usize)];
    let p = build_post_payload("标题", "正文 #测试话题[话题]#", &imgs, 0, None);
    assert_eq!(p["common"]["privacy_info"]["type"], 0);
    assert_eq!(p["common"]["privacy_info"]["op_type"], 1);
    assert_eq!(p["image_info"]["images"][0]["file_id"], "spectrum/fid1");
    let bb = p["common"]["business_binds"].as_str().unwrap();
    let _: serde_json::Value = serde_json::from_str(bb).unwrap();
    let extra = p["image_info"]["images"][0]["extra_info_json"].as_str().unwrap();
    let extra_v: serde_json::Value = serde_json::from_str(extra).unwrap();
    assert_eq!(extra_v["mimeType"], "image/png");
    assert!(p["video_info"].is_null());
}

#[test]
fn post_yes_runs_topic_upload_post_and_aborts_on_failure() {
    let tmp = std::env::temp_dir().join(format!("xhs-post-y-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok();
    let img1 = tmp.join("1.png");
    let img2 = tmp.join("2.png");
    sample_png(&img1);
    sample_png(&img2);
    let i1 = img1.to_str().unwrap();
    let i2 = img2.to_str().unwrap();

    // 1. 成功链路
    let m = spawn_backend(false, "200 OK", r#"{"code":0,"success":true,"data":{"note_id":"n-new"}}"#);
    let (c, so) = run_post(&["post", "--title", "标题", "--text", "正文", "--img", i1, "--img", i2, "--topic", "穿搭", "--yes"], m.port);
    assert_eq!(c, 0, "so={so}");
    let ev = m.events.lock().unwrap().clone();
    assert!(ev.iter().any(|x| x == "GET permit"));
    assert_eq!(ev.iter().filter(|x| *x == "PUT image").count(), 2);
    assert!(ev.iter().any(|x| x.starts_with("POST note rap=true")), "events={ev:?}");

    // 2. 第 2 张图上传失败 → 绝不调发布接口
    let m2 = spawn_backend(true, "200 OK", r#"{"code":0}"#);
    let (c2, _) = run_post(&["post", "--title", "标题", "--text", "正文", "--img", i1, "--img", i2, "--yes"], m2.port);
    assert_eq!(c2, 1);
    let ev2 = m2.events.lock().unwrap().clone();
    assert!(!ev2.iter().any(|x| x.starts_with("POST note")), "must NOT publish when upload fails: {ev2:?}");

    // 3. 发布遇 461 → 退出码 5 且只发一次发布请求
    let m3 = spawn_backend(false, "461 Unauthorized", r#"{"code":300015}"#);
    let (c3, _) = run_post(&["post", "--title", "标题", "--text", "正文", "--img", i1, "--yes"], m3.port);
    assert_eq!(c3, 5);
    let ev3 = m3.events.lock().unwrap().clone();
    assert_eq!(ev3.iter().filter(|x| x.starts_with("POST note")).count(), 1, "publish must not retry: {ev3:?}");
}