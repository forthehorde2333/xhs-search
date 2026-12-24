//! Task 4: 只读 + 限速 + 预算 + 风控熔断 MCP 测试（纯内存 duplex + 子进程 stdio）。

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

use xhs_cli::error::{ApiError, ErrorKind};
use xhs_cli::mcp::{DEFAULT_MAX_REQUESTS, HARD_MAX_REQUESTS, McpGuard, MIN_INTERVAL_SECS, run_mcp_io};

fn risk_err() -> ApiError {
    ApiError {
        kind: ErrorKind::RiskBlocked,
        code: Some(300012),
        message: "触发小红书 IP/签名风控拦截（code 300012/300015）".to_string(),
        verify_type: None,
        verify_uuid: None,
    }
}

fn login_err() -> ApiError {
    ApiError {
        kind: ErrorKind::LoginExpired,
        code: Some(-100),
        message: "登录态已过期".to_string(),
        verify_type: None,
        verify_uuid: None,
    }
}

fn call_line(id: i64, name: &str, args: Value) -> String {
    format!("{}\n", json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}}))
}

async fn run_lines(input: &str, guard: McpGuard, calls: Arc<StdMutex<Vec<(String, Value)>>>, responder: impl Fn(usize, &str, &Value) -> Result<Value, ApiError> + Send + 'static) -> Vec<Value> {
    let (client, server) = tokio::io::duplex(65536);
    let (r, w) = tokio::io::split(server);
    let guard = Arc::new(Mutex::new(guard));
    let handle = tokio::spawn(async move {
        let n = std::cell::Cell::new(0usize);
        run_mcp_io(r, w, guard, move |name: String, args: Value| {
            let idx = n.get();
            n.set(idx + 1);
            calls.lock().unwrap().push((name.clone(), args.clone()));
            let res = responder(idx, &name, &args);
            async move { res }
        }).await
    });
    let (mut cr, mut cw) = tokio::io::split(client);
    cw.write_all(input.as_bytes()).await.unwrap();
    cw.shutdown().await.unwrap();
    let mut out = String::new();
    cr.read_to_string(&mut out).await.unwrap();
    handle.await.unwrap().unwrap();
    out.lines().map(|l| serde_json::from_str(l).expect("stdout 每一行都必须是合法 JSON")).collect()
}

#[tokio::test]
async fn tools_list_exposes_exactly_two_readonly_tools_and_clean_stdout() {
    let calls = Arc::new(StdMutex::new(Vec::new()));
    let input = format!("{}\n{}\n{}\n{}\n",
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}),
    );
    let rows = run_lines(&input, McpGuard::new(10, Duration::ZERO), calls.clone(), |_, _, _| panic!("不应触发工具调用")).await;
    assert_eq!(rows.len(), 3, "initialize+ping+tools/list 共 3 个带 id 请求，notification 零输出: {rows:?}");
    for r in &rows { assert_eq!(r["jsonrpc"], "2.0"); }
    assert_eq!(rows[0]["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(rows[0]["result"]["serverInfo"]["name"], "xhs-cli");
    assert_eq!(rows[1]["result"], json!({}));
    let tools = rows[2]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"search_notes") && names.contains(&"read_note_basic"));
    for bad in ["comment", "like", "post", "edit", "fav", "upload"] { assert!(!names.contains(&bad)); }
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object");
        assert_eq!(t["inputSchema"]["additionalProperties"], false);
    }
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn unknown_tool_and_write_tool_call_rejected_without_network() {
    let calls = Arc::new(StdMutex::new(Vec::new()));
    let input = format!("{}{}", call_line(1, "like", json!({})), call_line(2, "post", json!({})));
    let rows = run_lines(&input, McpGuard::new(10, Duration::ZERO), calls.clone(), |_, _, _| Ok(json!({}))).await;
    assert_eq!(rows.len(), 2);
    for r in &rows {
        assert_eq!(r["result"]["isError"], true);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("仅提供只读"));
    }
    assert_eq!(calls.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn circuit_breaker_blocks_all_subsequent_calls_after_risk_blocked() {
    let calls = Arc::new(StdMutex::new(Vec::new()));
    let input = format!("{}{}",
        call_line(1, "search_notes", json!({"keyword":"咖啡"})),
        call_line(2, "read_note_basic", json!({"url_or_id":"https://www.xiaohongshu.com/explore/abc?xsec_token=t"})));
    let rows = run_lines(&input, McpGuard::new(10, Duration::ZERO), calls.clone(), |i, _, _| {
        if i == 0 { Err(risk_err()) } else { Ok(json!([{"note_id":"x"}])) }
    }).await;
    assert_eq!(rows[0]["result"]["isError"], true);
    assert_eq!(rows[1]["result"]["isError"], true);
    let t = rows[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(t.contains("风控") || t.contains("熔断"), "实际 text={t}");
    assert_eq!(calls.lock().unwrap().len(), 1, "熔断后不得再进 backend");
}

#[tokio::test]
async fn request_budget_enforced() {
    let calls = Arc::new(StdMutex::new(Vec::new()));
    let input: String = (1..=3).map(|i| call_line(i, "search_notes", json!({"keyword":"露营"}))).collect();
    let rows = run_lines(&input, McpGuard::new(2, Duration::ZERO), calls.clone(), |_, _, _| Ok(json!([]))).await;
    assert_eq!(rows[0]["result"]["isError"], false);
    assert_eq!(rows[1]["result"]["isError"], false);
    assert_eq!(rows[2]["result"]["isError"], true);
    assert!(rows[2]["result"]["content"][0]["text"].as_str().unwrap().contains("预算"));
    assert_eq!(calls.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn malformed_line_returns_parse_error_and_loop_survives() {
    let input = format!("not json\n{{broken\n{}\n", json!({"jsonrpc":"2.0","id":9,"method":"ping"}));
    let rows = run_lines(&input, McpGuard::new(10, Duration::ZERO), Arc::new(StdMutex::new(Vec::new())), |_, _, _| Ok(json!({}))).await;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["error"]["code"], -32700);
    assert_eq!(rows[0]["id"], Value::Null);
    assert_eq!(rows[1]["error"]["code"], -32700);
    assert_eq!(rows[2]["id"], 9);
    assert_eq!(rows[2]["result"], json!({}));
}

#[tokio::test]
async fn unknown_method_and_invalid_search_args() {
    let calls = Arc::new(StdMutex::new(Vec::new()));
    let long_kw = "长".repeat(101);
    let input = format!("{}{}{}{}{}",
        json!({"jsonrpc":"2.0","id":1,"method":"no/such"}) , "\n",
        call_line(2, "search_notes", json!({"keyword":""})),
        call_line(3, "search_notes", json!({"keyword":"  "})),
        call_line(4, "search_notes", json!({"keyword":long_kw})),
    );
    let rows = run_lines(&input, McpGuard::new(10, Duration::ZERO), calls.clone(), |_, _, _| Ok(json!([]))).await;
    assert_eq!(rows[0]["error"]["code"], -32601);
    assert_eq!(rows[1]["result"]["isError"], true);
    assert_eq!(rows[2]["result"]["isError"], true);
    assert_eq!(rows[3]["result"]["isError"], true);
    assert_eq!(calls.lock().unwrap().len(), 0, "参数非法不占预算不调 backend");
}

#[tokio::test]
async fn login_expired_hint_and_guard_state_methods() {
    let calls = Arc::new(StdMutex::new(Vec::new()));
    let rows = run_lines(&call_line(1, "search_notes", json!({"keyword":"ok"})), McpGuard::new(10, Duration::ZERO), calls, |_, _, _| Err(login_err())).await;
    assert_eq!(rows[0]["result"]["isError"], true);
    let text = rows[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("login"), "登录失效应提示 login: {text}");

    let mut g = McpGuard::new(9999, Duration::from_secs(3));
    assert!(!g.is_circuit_open());
    let d1 = g.before_request().unwrap();
    assert_eq!(d1, Duration::ZERO);
    let d2 = g.before_request().unwrap();
    assert!(d2 > Duration::from_millis(2000) && d2 <= Duration::from_secs(3));
    g.trip_circuit("手动熔断");
    assert!(g.is_circuit_open());
    assert!(g.before_request().is_err());
    let mut g2 = McpGuard::new(0, Duration::ZERO);
    assert!(g2.before_request().is_ok(), "max_requests 至少 clamp 到 1");
}

fn tmp_home(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("xhs-mcp-test-{}-{tag}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    dir
}

#[test]
fn mcp_subprocess_stdio_smoke_clean_lines_and_cli_args() {
    let home = tmp_home("smoke");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_xhs-cli"))
        .arg("mcp")
        .env("XHS_HOME", &home)
        .env_remove("XHS_EDITH_BASE_URL_OVERRIDE")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn().unwrap();
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().unwrap();
        stdin.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\n").unwrap();
        stdin.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n").unwrap();
        stdin.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n").unwrap();
        stdin.write_all(b"garbage line\n").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 3, "initialize + tools/list + 1 parse error，无 notification 响应: {stdout}");
    for l in &lines { let _: Value = serde_json::from_str(l).expect("子进程 stdout 必须全是 JSON"); }

    // 非数字 --max-requests → 退出码 2 且 stdout 为空
    let bad = std::process::Command::new(env!("CARGO_BIN_EXE_xhs-cli"))
        .args(["mcp", "--max-requests", "abc"])
        .env("XHS_HOME", &home)
        .output().unwrap();
    assert_eq!(bad.status.code(), Some(2));
    assert!(bad.stdout.is_empty(), "参数错误绝不能污染 stdout");
    assert!(!bad.stderr.is_empty());
}

#[test]
fn mcp_subprocess_risk_461_trips_breaker_and_max_requests_clamped() {
    // 本地 mock server：所有请求一律回 HTTP 461；记录请求次数。
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits2 = hits.clone();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = stop.clone();
    let srv = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        while !stop2.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    use std::io::{Read, Write};
                    stream.set_nonblocking(false).unwrap();
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    loop {
                        match stream.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&tmp[..n]);
                                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                    let headers = String::from_utf8_lossy(&buf[..pos]).to_string();
                                    let cl = headers.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                                    if buf.len() >= pos + 4 + cl { break; }
                                }
                            }
                        }
                    }
                    hits2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let body = "{\"code\":300012,\"success\":false,\"msg\":\"risk\"}";
                    let resp = format!("HTTP/1.1 461 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => break,
            }
        }
    });

    let home = tmp_home("461");
    let cookies_json = serde_json::json!({"cookies":[{"name":"a1","value":"test-a1-value"},{"name":"gid","value":"test-gid-value"},{"name":"web_session","value":"test-ws-value"}]}).to_string();
    std::fs::write(home.join("bin").join("cookies.json"), cookies_json).unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_xhs-cli"))
        .args(["mcp", "--max-requests", "9999"])
        .env("XHS_HOME", &home)
        .env("XHS_EDITH_BASE_URL_OVERRIDE", format!("http://{addr}"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn().unwrap();
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().unwrap();
        for i in 1..=5 {
            writeln!(stdin, "{}", call_line(i, "search_notes", json!({"keyword":"test"}))).unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = srv.join();
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let rows: Vec<Value> = stdout.lines().map(|l| serde_json::from_str(l).expect("stdout 全为 JSON")).collect();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["result"]["isError"], true);
    for r in &rows[1..] { assert_eq!(r["result"]["isError"], true); }
    let first_text = rows[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(first_text.contains("风控"), "首次风控提示: {first_text}");
    assert!(first_text.chars().count() < 1000);
    let n_hits = hits.load(std::sync::atomic::Ordering::Relaxed);
    assert!(n_hits >= 1 && n_hits <= 2, "461 后必须熔断，mock server 不应收到后续工具请求，实际请求数={n_hits}");
    assert_eq!(MIN_INTERVAL_SECS, 3);
    assert_eq!(DEFAULT_MAX_REQUESTS, 100);
    assert_eq!(HARD_MAX_REQUESTS, 500);
}

#[test]
fn mcp_subprocess_missing_token_makes_zero_network_requests() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits2 = hits.clone();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = stop.clone();
    let srv = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        while !stop2.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    use std::io::{Read, Write};
                    hits2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    stream.set_nonblocking(false).unwrap();
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf);
                    let body = "{\"code\":-100,\"success\":false}";
                    let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => break,
            }
        }
    });

    let home = tmp_home("no-token");
    let cookies_json = json!({"cookies":[{"name":"a1","value":"test-a1-value"},{"name":"gid","value":"test-gid-value"}]}).to_string();
    std::fs::write(home.join("bin").join("cookies.json"), cookies_json).unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_xhs-cli"))
        .arg("mcp")
        .env("XHS_HOME", &home)
        .env("XHS_EDITH_BASE_URL_OVERRIDE", format!("http://{addr}"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn().unwrap();
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "{}", call_line(1, "read_note_basic", json!({"url_or_id":"68abc1234567890abcdef123456"}))).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = srv.join();
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let rows: Vec<Value> = stdout.lines().map(|l| serde_json::from_str(l).expect("合法 JSON")).collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["result"]["isError"], true);
    let text = rows[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("xsec_token") || text.contains("链接"), "提示应说明补 token 或带链接: {text}");
    assert_eq!(hits.load(std::sync::atomic::Ordering::Relaxed), 0, "缺 token 本地预检失败必须 0 网络请求");
}

#[test]
fn mcp_selftest_flag_does_not_trigger_global_selftest() {
    let home = tmp_home("selftest");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xhs-cli"))
        .args(["mcp", "--selftest"])
        .env("XHS_HOME", &home)
        .output().unwrap();
    assert_eq!(out.status.code(), Some(2), "stdout={} stderr={}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.stdout.is_empty(), "mcp --selftest stdout 必须为空");
}

