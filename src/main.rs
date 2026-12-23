use xhs_search::cli::{cmd_check, cmd_fetch, cmd_search, selftest};
use xhs_search::interact_api::{comment_payload, comment_like_payload, delete_comment_payload, exec_write_post, note_fav_payload, note_like_payload};
use xhs_search::error::{exit_code_of};
use xhs_search::login::{clear_pending_state, login_send, login_verify};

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
    } else if matches!(argv.first().map(|s| s.as_str()), Some("comment" | "delete-comment" | "like" | "fav" | "like-comment")) {
        cmd_write_interact(env.as_deref(), &argv).await
    } else {
        println!("用法:");
        println!("  xhs-search.exe search \"<关键词>\" [条数]");
        println!("  xhs-search.exe fetch <目录> --picks 1,3,5");
        println!("  xhs-search.exe login send <手机号>");
        println!("  xhs-search.exe login verify <手机号> <验证码>");
        println!("  xhs-search.exe comment <note_id> --text 内容 [--reply ID] [--yes] [--json]");
        println!("  xhs-search.exe delete-comment <note_id> <comment_id> [--yes] [--json]");
        println!("  xhs-search.exe like <note_id> [--undo] [--yes] [--json]");
        println!("  xhs-search.exe fav <note_id> [--undo] [--yes] [--json]");
        println!("  xhs-search.exe like-comment <note_id> <comment_id> [--undo] [--yes] [--json]");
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
                "msg": format!("Error: {msg}")
            }));
        }
    }
    0
}

fn opt_flag(argv: &[String], flag: &str) -> Option<String> {
    argv.iter().position(|a| a == flag).and_then(|i| argv.get(i + 1)).cloned()
}

async fn cmd_write_interact(env: Option<&str>, argv: &[String]) -> i32 {
    let cmd = argv[0].as_str();
    let has_yes = argv.iter().any(|a| a == "--yes");
    let undo = argv.iter().any(|a| a == "--undo");
    // 注意位置参数提取：跳过 --text / --reply 的 value
    let mut pos: Vec<String> = Vec::new();
    let mut text_val: Option<String> = None;
    let mut reply_val: Option<String> = None;
    let mut i = 1;
    while i < argv.len() {
        let a = argv[i].as_str();
        match a {
            "--yes" | "--undo" | "--json" => { i += 1; }
            "--text" | "--reply" => {
                if let Some(v) = argv.get(i + 1) {
                    if a == "--text" { text_val = Some(v.clone()); } else { reply_val = Some(v.clone()); }
                    i += 2;
                } else {
                    emit_json(&serde_json::json!({"ok": false, "msg": format!("参数 {a} 缺少值")}));
                    return 2;
                }
            }
            other if other.starts_with("--") => {
                emit_json(&serde_json::json!({"ok": false, "msg": format!("未知参数 {other}")}));
                return 2;
            }
            other => { pos.push(other.to_string()); i += 1; }
        }
    }

    let built: Result<(&str, serde_json::Value), String> = match cmd {
        "comment" => {
            let note = pos.first().map(|s| s.as_str()).unwrap_or("");
            let txt = text_val.as_deref().unwrap_or("");
            comment_payload(note, txt, reply_val.as_deref()).map(|v| ("/api/sns/web/v1/comment/post", v))
        }
        "delete-comment" => {
            let note = pos.first().map(|s| s.as_str()).unwrap_or("");
            let cid = pos.get(1).map(|s| s.as_str()).unwrap_or("");
            delete_comment_payload(note, cid).map(|v| ("/api/sns/web/v1/comment/delete", v))
        }
        "like" => {
            let note = pos.first().map(|s| s.as_str()).unwrap_or("");
            let ep = if undo { "/api/sns/web/v1/note/dislike" } else { "/api/sns/web/v1/note/like" };
            note_like_payload(note).map(|v| (ep, v))
        }
        "fav" => {
            let note = pos.first().map(|s| s.as_str()).unwrap_or("");
            let ep = if undo { "/api/sns/web/v1/note/uncollect" } else { "/api/sns/web/v1/note/collect" };
            note_fav_payload(note).map(|v| (ep, v))
        }
        "like-comment" => {
            let note = pos.first().map(|s| s.as_str()).unwrap_or("");
            let cid = pos.get(1).map(|s| s.as_str()).unwrap_or("");
            let ep = if undo { "/api/sns/web/v1/comment/dislike" } else { "/api/sns/web/v1/comment/like" };
            comment_like_payload(note, cid).map(|v| (ep, v))
        }
        _ => Err("未知写命令".to_string()),
    };

    let (endpoint, payload) = match built {
        Ok(x) => x,
        Err(msg) => {
            emit_json(&serde_json::json!({ "ok": false, "msg": msg }));
            return 2;
        }
    };

    if !has_yes {
        emit_json(&serde_json::json!({
            "ok": true,
            "dry_run": true,
            "action": cmd,
            "endpoint": endpoint,
            "preview": payload,
            "msg": "预览：未发送任何请求；确认无误后加 --yes 才会执行"
        }));
        return 0;
    }

    let mut session = match xhs_search::session::build_session(env) {
        Ok(s) => s,
        Err(e) => {
            emit_json(&serde_json::json!({ "ok": false, "msg": e }));
            return 1;
        }
    };
    if let Err(e) = xhs_search::session::bootstrap(&mut session).await {
        emit_json(&serde_json::json!({ "ok": false, "msg": e }));
        return 1;
    }
    match exec_write_post(&mut session, endpoint, &payload).await {
        Ok(v) => {
            emit_json(&serde_json::json!({
                "ok": true,
                "dry_run": false,
                "action": cmd,
                "result": v,
                "tip": "写请求已提交一次；平台可能存在审核或影子折叠，请勿重复发送，可稍后人工查看公开状态"
            }));
            0
        }
        Err(e) => {
            emit_json(&serde_json::json!({
                "ok": false,
                "msg": e.message,
                "verify_type": e.verify_type,
                "verify_uuid": e.verify_uuid
            }));
            exit_code_of(&e)
        }
    }
}
