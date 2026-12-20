use xhs_search_rs::cli::{cmd_check, cmd_fetch, cmd_search, selftest};
use xhs_search_rs::login::{clear_pending_state, login_send, login_verify};

#[tokio::main]
async fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let env = std::env::var("XHS_HOME").ok();
    let code = if argv.iter().any(|a| a == "--selftest") {
        selftest()
    } else if argv.first().map(|s| s.as_str()) == Some("search")
        && argv.get(1).map(|s| !s.is_empty()).unwrap_or(false)
    {
        let count = argv
            .get(2)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(20);
        cmd_search(env.as_deref(), &argv[1], count).await
    } else if argv.first().map(|s| s.as_str()) == Some("fetch")
        && argv.get(1).map(|s| !s.is_empty()).unwrap_or(false)
    {
        let i = argv.iter().position(|a| a == "--picks");
        let picks = match i {
            Some(idx) if idx > 0 => argv.get(idx + 1).map(|s| s.as_str()).unwrap_or(""),
            _ => "",
        };
        cmd_fetch(env.as_deref(), &argv[1], picks).await
    } else if argv.first().map(|s| s.as_str()) == Some("check") {
        cmd_check(env.as_deref())
    } else if argv.first().map(|s| s.as_str()) == Some("login") {
        cmd_login(env.as_deref(), &argv).await
    } else {
        println!("用法:");
        println!("  xhs-search.exe search \"<关键词>\" [条数]");
        println!("  xhs-search.exe fetch <目录> --picks 1,3,5");
        println!("  xhs-search.exe login send <手机号>");
        println!("  xhs-search.exe login verify <手机号> <验证码>");
        println!("  xhs-search.exe check | --selftest");
        0
    };
    std::process::exit(code);
}

fn emit_json(value: &serde_json::Value) {
    match serde_json::to_string(value) {
        Ok(s) => println!("{s}"),
        Err(e) => println!("{{\"ok\":false,\"msg\":\"JSON 序列化失败: {e}\"}}"),
    }
}

async fn cmd_login(env: Option<&str>, argv: &[String]) -> i32 {
    let sub = argv.get(1).map(|s| s.as_str()).unwrap_or("");
    let phone = argv.get(2).map(|s| s.as_str()).unwrap_or("");
    let code = argv.get(3).map(|s| s.as_str()).unwrap_or("");
    let valid = match sub {
        "send" => !phone.is_empty(),
        "verify" => !phone.is_empty() && !code.is_empty(),
        _ => false,
    };
    if !valid {
        emit_json(&serde_json::json!({
            "ok": false,
            "msg": "usage: send <phone> | verify <phone> <code>"
        }));
        return 0;
    }
    let result = if sub == "send" {
        login_send(env, phone).await
    } else {
        login_verify(env, phone, code).await
    };
    match result {
        Ok(v) => emit_json(&v),
        Err(e) => {
            if sub == "verify" {
                clear_pending_state(env);
            }
            let msg: String = e.chars().take(300).collect();
            emit_json(&serde_json::json!({
                "ok": false,
                "msg": format!("RuntimeError: {msg}")
            }));
        }
    }
    0
}
