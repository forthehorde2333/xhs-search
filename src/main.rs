use xhs_cli::cli::{FetchNoteOptions, cmd_check, cmd_fetch, cmd_fetch_note, cmd_search, selftest};
use xhs_cli::interact_api::{comment_payload, comment_like_payload, delete_comment_payload, exec_write_post, note_fav_payload, note_like_payload};
use xhs_cli::error::{exit_code_of};
use xhs_cli::login::{clear_pending_state, login_send, login_verify};

#[tokio::main]
async fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let env = std::env::var("XHS_HOME").ok();
    let code = if argv.first().map(|s| s.as_str()) == Some("--selftest") {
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
        && argv.iter().any(|a| a == "--note")
    {
        cmd_fetch_note_args(env.as_deref(), &argv).await
    } else if argv.first().map(|s| s.as_str()) == Some("fetch")
        && argv.get(1).map(|s| !s.is_empty()).unwrap_or(false)
    {
        let i = argv.iter().position(|a| a == "--picks");
        let picks = match i {
            Some(idx) if idx > 0 => argv.get(idx + 1).map(|s| s.as_str()).unwrap_or(""),
            _ => "",
        };
        cmd_fetch(env.as_deref(), &argv[1], picks).await
    } else if argv.first().map(|s| s.as_str()) == Some("doctor") {
        xhs_cli::doctor::cmd_doctor(
            env.as_deref(),
            xhs_cli::doctor::DoctorOptions {
                check_network: argv.iter().any(|a| a == "--check-network"),
                json: argv.iter().any(|a| a == "--json"),
            },
        )
        .await
    } else if argv.first().map(|s| s.as_str()) == Some("mcp") {
        match parse_mcp_max_requests(&argv) {
            Ok(n) => xhs_cli::mcp::cmd_mcp(env.as_deref(), n).await,
            Err(msg) => {
                eprintln!("{msg}");
                2
            }
        }
    } else if argv.first().map(|s| s.as_str()) == Some("check") {
        cmd_check(env.as_deref())
    } else if argv.first().map(|s| s.as_str()) == Some("login") {
        cmd_login(env.as_deref(), &argv).await
    } else if argv.first().map(|s| s.as_str()) == Some("post") {
        cmd_creator_post(&argv).await
    } else if argv.first().map(|s| s.as_str()) == Some("edit") {
        cmd_edit_args(env.as_deref(), &argv).await
    } else if argv.first().map(|s| s.as_str()) == Some("edit-status") {
        cmd_edit_status_args(env.as_deref(), &argv).await
    } else if argv.first().map(|s| s.as_str()) == Some("upload") {
        cmd_upload(&argv).await
    } else if argv.first().map(|s| s.as_str()) == Some("risk-verify") {
        cmd_risk_verify(env.as_deref(), &argv).await
    } else if matches!(argv.first().map(|s| s.as_str()), Some("comment" | "delete-comment" | "like" | "fav" | "like-comment")) {
        cmd_write_interact(env.as_deref(), &argv).await
    } else {
        println!("用法:");
        println!("  xhs-cli.exe search \"<关键词>\" [条数]");
        println!("  xhs-cli.exe fetch <目录> --picks 1,3,5");
        println!("  xhs-cli.exe fetch --note <URL或note_id> [--note ...] [--token T] [--comments] [--images] [--out 目录]");
        println!("  xhs-cli.exe login send <手机号>");
        println!("  xhs-cli.exe login verify <手机号> <验证码>");
        println!("  xhs-cli.exe comment <note_id> --text 内容 [--reply ID] [--yes] [--json]");
        println!("  xhs-cli.exe delete-comment <note_id> <comment_id> [--yes] [--json]");
        println!("  xhs-cli.exe like <note_id> [--undo] [--yes] [--json]");
        println!("  xhs-cli.exe fav <note_id> [--undo] [--yes] [--json]");
        println!("  xhs-cli.exe like-comment <note_id> <comment_id> [--undo] [--yes] [--json]");
        println!("  xhs-cli.exe check | --selftest");
        println!("  xhs-cli.exe doctor [--check-network] [--json]");
        println!("  xhs-cli.exe edit <note_id/URL> [--title T] [--text C] [--topic 话题]... [--img 路径]... [--private|--public] [--yes] [--json]");
        println!("  xhs-cli.exe edit-status <note_id/URL> [--json]");
        println!("  xhs-cli.exe mcp [--max-requests 100]");
        0
    };
    std::process::exit(code);
}

fn parse_mcp_max_requests(argv: &[String]) -> Result<usize, String> {
    let mut max = xhs_cli::mcp::DEFAULT_MAX_REQUESTS;
    let mut i = 1;
    while i < argv.len() {
        if argv[i] == "--max-requests" {
            let raw = argv.get(i + 1).ok_or_else(|| "参数 --max-requests 缺少数值".to_string())?;
            let parsed = raw.parse::<usize>().map_err(|_| format!("参数 --max-requests 必须是非负整数，收到: {raw}"))?;
            if parsed > xhs_cli::mcp::HARD_MAX_REQUESTS {
                eprintln!("warn: --max-requests {parsed} 超过硬上限 500，已按 500 封顶");
                max = xhs_cli::mcp::HARD_MAX_REQUESTS;
            } else {
                max = parsed;
            }
            i += 2;
        } else {
            return Err(format!("未知参数: {}", argv[i]));
        }
    }
    Ok(max)
}

async fn cmd_fetch_note_args(env: Option<&str>, argv: &[String]) -> i32 {
    let mut targets = Vec::new();
    let mut token: Option<String> = None;
    let mut out_dir: Option<std::path::PathBuf> = None;
    let mut comments = false;
    let mut images = false;
    let mut i = 1usize;
    while i < argv.len() {
        let flag = argv[i].as_str();
        let take_value = |i: usize, flag: &str| -> Result<&str, String> {
            match argv.get(i + 1) {
                Some(v) if !v.is_empty() && !v.starts_with("--") => Ok(v.as_str()),
                _ => Err(format!("参数错误：{flag} 缺少参数值")),
            }
        };
        match flag {
            "--note" => match take_value(i, flag) {
                Ok(v) => {
                    targets.push(v.to_string());
                    i += 2;
                }
                Err(e) => {
                    eprintln!("{e}");
                    return 2;
                }
            },
            "--token" => match take_value(i, flag) {
                Ok(v) => {
                    token = Some(v.to_string());
                    i += 2;
                }
                Err(e) => {
                    eprintln!("{e}");
                    return 2;
                }
            },
            "--out" => match take_value(i, flag) {
                Ok(v) => {
                    out_dir = Some(std::path::PathBuf::from(v));
                    i += 2;
                }
                Err(e) => {
                    eprintln!("{e}");
                    return 2;
                }
            },
            "--comments" => {
                comments = true;
                i += 1;
            }
            "--images" => {
                images = true;
                i += 1;
            }
            _ => {
                eprintln!("参数错误：未知参数 {flag}");
                return 2;
            }
        }
    }
    cmd_fetch_note(
        env,
        FetchNoteOptions {
            targets,
            token,
            comments,
            images,
            out_dir,
        },
    )
    .await
}


fn cmd_edit_parse_error(msg: &str) -> i32 {
    emit_json(&serde_json::json!({"ok": false, "action": "edit", "code": 2, "msg": msg}));
    2
}

async fn cmd_edit_args(env: Option<&str>, argv: &[String]) -> i32 {
    use xhs_cli::edit_api::EditOptions;
    let mut opts = EditOptions::default();
    let mut yes = false;
    let mut json_out = false;
    let mut note_arg: Option<String> = None;
    let mut private_flag = false;
    let mut public_flag = false;

    let mut i = 1usize;
    while i < argv.len() {
        let a = argv[i].as_str();
        match a {
            "--title" | "--text" | "--topic" | "--img" => {
                let Some(val) = argv.get(i + 1) else {
                    return cmd_edit_parse_error(&format!("参数 {a} 缺少值"));
                };
                if val.starts_with("--") {
                    return cmd_edit_parse_error(&format!("参数 {a} 缺少值（收到 {val}）"));
                }
                match a {
                    "--title" => opts.title = Some(val.clone()),
                    "--text" => opts.text = Some(val.clone()),
                    "--topic" => opts.topics.push(val.clone()),
                    _ => opts.images.push(std::path::PathBuf::from(val)),
                }
                i += 2;
            }
            "--private" => { private_flag = true; i += 1; }
            "--public" => { public_flag = true; i += 1; }
            "--yes" => { yes = true; i += 1; }
            "--json" => { json_out = true; i += 1; }
            s if s.starts_with("--") => {
                return cmd_edit_parse_error(&format!("未知参数: {s}"));
            }
            _ => {
                if note_arg.is_some() {
                    return cmd_edit_parse_error(&format!("多余的位置参数: {a}"));
                }
                note_arg = Some(a.to_string());
                i += 1;
            }
        }
    }

    if private_flag && public_flag {
        return cmd_edit_parse_error("--private 与 --public 不能同时使用");
    }
    opts.privacy = if private_flag { Some(1) } else if public_flag { Some(0) } else { None };
    let Some(note) = note_arg else {
        return cmd_edit_parse_error("缺少位置参数 <note_id/URL>：xhs-cli edit <note_id/URL> [修改项] [--yes]");
    };
    xhs_cli::edit_api::cmd_edit(env, &note, opts, yes, json_out).await
}

async fn cmd_edit_status_args(env: Option<&str>, argv: &[String]) -> i32 {
    let mut note_arg: Option<String> = None;
    let mut json_out = false;
    for a in argv.iter().skip(1) {
        match a.as_str() {
            "--json" => json_out = true,
            s if s.starts_with("--") => {
                emit_json(&serde_json::json!({"ok": false, "action": "edit-status", "code": 2, "msg": format!("未知参数: {s}")}));
                return 2;
            }
            _ => {
                if note_arg.is_some() {
                    emit_json(&serde_json::json!({"ok": false, "action": "edit-status", "code": 2, "msg": format!("多余的位置参数: {a}")}));
                    return 2;
                }
                note_arg = Some(a.clone());
            }
        }
    }
    let Some(note) = note_arg else {
        emit_json(&serde_json::json!({"ok": false, "action": "edit-status", "code": 2, "msg": "缺少位置参数 <note_id/URL>"}));
        return 2;
    };
    xhs_cli::edit_api::cmd_edit_status(env, &note, json_out).await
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
        "import-cookie" => {
            return cmd_import_cookie(env, argv);
        }
        _ => false,
    };
    if !valid {
        emit_json(&serde_json::json!({
            "ok": false,
            "msg": "用法：login send <手机号> 或 login verify <手机号> <验证码>"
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
                "msg": format!("错误：{msg}")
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
            "warning": payload.get("content").and_then(|c| c.as_str()).and_then(xhs_cli::creator::risk_warning),
            "msg": "预览：未发送任何请求；确认无误后加 --yes 才会执行"
        }));
        return 0;
    }

    let mut session = match xhs_cli::session::build_session(env) {
        Ok(s) => s,
        Err(e) => {
            emit_json(&serde_json::json!({ "ok": false, "msg": e }));
            return 1;
        }
    };
    if let Err(e) = xhs_cli::session::bootstrap_typed(&mut session).await {
        emit_json(&serde_json::json!({ "ok": false, "msg": e.message, "verify_type": e.verify_type, "verify_uuid": e.verify_uuid }));
        return xhs_cli::error::exit_code_of(&e);
    }
    match exec_write_post(&mut session, endpoint, &payload).await {
        Ok(v) => {
            emit_json(&serde_json::json!({
                "ok": true,
                "dry_run": false,
                "action": cmd,
                "warning": payload.get("content").and_then(|c| c.as_str()).and_then(xhs_cli::creator::risk_warning),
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

async fn cmd_risk_verify(env: Option<&str>, argv: &[String]) -> i32 {
    use xhs_cli::http::post_api_typed;
    use xhs_cli::risk_verify::{QrScanState, extract_rid, parse_qr_init, parse_qr_status, qr_init_body, qr_status_body};

    let mut verify_uuid = opt_flag(argv, "--verify-uuid");
    let mut verify_type = opt_flag(argv, "--verify-type").unwrap_or_else(|| "124".to_string());
    let verify_biz = opt_flag(argv, "--verify-biz").unwrap_or_else(|| "461".to_string());
    let timeout_secs: u64 = opt_flag(argv, "--timeout").and_then(|s| s.parse().ok()).unwrap_or(120);

    // 安全引导：重跑 websectiga → activate → webprofile（显式命令才执行）
    let mut sec_session = match xhs_cli::login::refresh_security_session(env).await {
        Ok(s) => s,
        Err(e) => {
            emit_json(&serde_json::json!({"ok": false, "msg": format!("安全引导失败：{e}")}));
            return 1;
        }
    };

    // 若未给 uuid：对只读 user/me 发一次 GET 探针拿 461 头（单次、不重试）
    if verify_uuid.as_deref().unwrap_or("").is_empty() {
        let mut probe = match xhs_cli::session::build_session(env) {
            Ok(s) => s,
            Err(e) => {
                emit_json(&serde_json::json!({"ok": false, "msg": e}));
                return 1;
            }
        };
        let overrides = xhs_cli::headers::SignOverrides::default();
        let url = xhs_cli::http::full_url("/api/sns/web/v2/user/me");
        if let Ok((headers, _)) = xhs_cli::headers::signed_request_params(&mut probe, "/api/sns/web/v2/user/me", "", "GET", &overrides) {
            match xhs_cli::http::send_request(&probe.client, "GET", &url, &headers, None, Some(std::time::Duration::from_secs(15))).await {
                Ok(raw) => {
                    if raw.status == 461 || raw.status == 471 {
                        verify_uuid = raw.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("verifyuuid")).map(|(_, v)| v.clone());
                        if let Some(vt) = raw.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("verifytype")).map(|(_, v)| v.clone()) {
                            verify_type = vt;
                        }
                    } else {
                        emit_json(&serde_json::json!({
                            "ok": true,
                            "msg": format!("当前会话未触发验证码风控（探针返回 HTTP {}），无需解封", raw.status),
                            "need_verify": false
                        }));
                        return 0;
                    }
                }
                Err(e) => {
                    emit_json(&serde_json::json!({"ok": false, "msg": format!("只读探针失败：{e}")}));
                    return 1;
                }
            }
        }
    }

    let Some(vuuid) = verify_uuid.filter(|s| !s.is_empty()) else {
        emit_json(&serde_json::json!({"ok": false, "msg": "未获取到 verifyUuid，请用 --verify-uuid 与 --verify-type 显式指定"}));
        return 2;
    };

    let init_ep = "/api/redcaptcha/v2/qr/init";
    let init_body = qr_init_body(&vuuid, &verify_type, &verify_biz);
    let init_resp = match post_api_typed(&mut sec_session, init_ep, &init_body.to_string()).await {
        Ok(v) => v,
        Err(e) => {
            emit_json(&serde_json::json!({"ok": false, "msg": e.message, "verify_type": e.verify_type, "verify_uuid": e.verify_uuid}));
            return xhs_cli::error::exit_code_of(&e);
        }
    };
    let qr_url = match parse_qr_init(&init_resp) {
        Ok(u) => u,
        Err(msg) => {
            emit_json(&serde_json::json!({"ok": false, "msg": msg}));
            return 1;
        }
    };
    let Some(rid) = extract_rid(&init_resp) else {
        emit_json(&serde_json::json!({"ok": true, "qr_url": qr_url, "msg": "已生成二维码链接（响应未含 rid，无法轮询），请用 App 扫码并自行确认验证结果"}));
        return 0;
    };

    eprintln!("请用【小红书 App】扫描或打开以下链接完成验证（有效期约 120 秒）：\n{qr_url}");
    emit_json(&serde_json::json!({"ok": true, "stage": "qr_ready", "qr_url": qr_url, "rid": rid}));

    let started = std::time::Instant::now();
    let status_ep = "/api/redcaptcha/v2/qr/status/query";
    let body = qr_status_body(&rid).to_string();
    while started.elapsed().as_secs() < timeout_secs {
        tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
        let resp = match post_api_typed(&mut sec_session, status_ep, &body).await {
            Ok(v) => v,
            Err(e) => {
                emit_json(&serde_json::json!({"ok": false, "msg": e.message, "verify_type": e.verify_type, "verify_uuid": e.verify_uuid}));
                return xhs_cli::error::exit_code_of(&e);
            }
        };
        match parse_qr_status(&resp) {
            QrScanState::Passed => {
                emit_json(&serde_json::json!({"ok": true, "verified": true, "msg": "扫码验证已通过"}));
                return 0;
            }
            QrScanState::Failed => {
                emit_json(&serde_json::json!({"ok": false, "msg": "扫码验证被取消、失败或二维码过期"}));
                return 4;
            }
            QrScanState::Waiting => {}
        }
    }
    emit_json(&serde_json::json!({"ok": false, "msg": format!("等待扫码超时（{timeout_secs} 秒）")}));
    4
}

async fn cmd_upload(argv: &[String]) -> i32 {
    use xhs_cli::creator::{image_size, upload_one_image};

    let has_yes = argv.iter().any(|a| a == "--yes");
    let files: Vec<String> = argv[1..].iter().filter(|a| !a.starts_with("--")).cloned().collect();
    if files.is_empty() {
        emit_json(&serde_json::json!({"ok": false, "msg": "请至少指定一张图片路径：upload <图片路径>... [--yes] [--json]"}));
        return 2;
    }
    let mut file_info = Vec::new();
    for f in &files {
        let p = std::path::Path::new(f);
        match std::fs::read(p) {
            Ok(bytes) => match image_size(&bytes) {
                Some((w, h, mime)) => file_info.push(serde_json::json!({"path": f, "bytes": bytes.len(), "width": w, "height": h, "mime": mime})),
                None => {
                    emit_json(&serde_json::json!({"ok": false, "msg": format!("不支持的图片格式或无法解析宽高：{f}")}));
                    return 2;
                }
            },
            Err(e) => {
                emit_json(&serde_json::json!({"ok": false, "msg": format!("读取图片失败 {f}：{e}")}));
                return 2;
            }
        }
    }

    if !has_yes {
        emit_json(&serde_json::json!({
            "ok": true,
            "dry_run": true,
            "action": "upload",
            "files": file_info,
            "msg": "预览：未请求上传许可也未上传任何文件；确认无误后加 --yes 才会上传"
        }));
        return 0;
    }

    let env = std::env::var("XHS_HOME").ok();
    let mut session = match xhs_cli::session::build_session(env.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            emit_json(&serde_json::json!({"ok": false, "msg": e}));
            return 1;
        }
    };
    let mut uploaded = Vec::new();
    for f in &files {
        match upload_one_image(&mut session, std::path::Path::new(f)).await {
            Ok(u) => uploaded.push(serde_json::json!({"file_id": u.file_id, "spectrum": format!("spectrum/{}", u.file_id), "width": u.width, "height": u.height, "mime": u.mime, "bytes": u.file_size})),
            Err(e) => {
                emit_json(&serde_json::json!({"ok": false, "msg": e.message, "uploaded_so_far": uploaded}));
                return xhs_cli::error::exit_code_of(&e);
            }
        }
    }
    emit_json(&serde_json::json!({
        "ok": true,
        "dry_run": false,
        "action": "upload",
        "images": uploaded,
        "tip": "图片已上传到小红书图床（图床文件不可自行删除），可使用 file_id / spectrum 用于后续发帖"
    }));
    0
}

async fn cmd_creator_post(argv: &[String]) -> i32 {
    use xhs_cli::creator::{build_post_payload, post_note_typed, search_topic_name, upload_one_image};
    use xhs_cli::error::exit_code_of;

    let has_yes = argv.iter().any(|a| a == "--yes");
    let is_private = argv.iter().any(|a| a == "--private");
    let mut title: Option<String> = None;
    let mut text: Option<String> = None;
    let mut imgs: Vec<String> = Vec::new();
    let mut topics: Vec<String> = Vec::new();

    let mut i = 1;
    while i < argv.len() {
        let a = argv[i].as_str();
        match a {
            "--yes" | "--private" | "--json" => { i += 1; }
            "--title" | "--text" | "--img" | "--topic" => {
                if let Some(v) = argv.get(i + 1) {
                    match a {
                        "--title" => title = Some(v.clone()),
                        "--text" => text = Some(v.clone()),
                        "--img" => imgs.push(v.clone()),
                        "--topic" => topics.push(v.clone()),
                        _ => {}
                    }
                    i += 2;
                } else {
                    emit_json(&serde_json::json!({"ok": false, "msg": format!("参数 {a} 缺少值")}));
                    return 2;
                }
            }
            other => {
                emit_json(&serde_json::json!({"ok": false, "msg": format!("未知参数 {other}")}));
                return 2;
            }
        }
    }

    let Some(title_v) = title.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        emit_json(&serde_json::json!({"ok": false, "msg": "标题不能为空：--title <标题>"}));
        return 2;
    };
    if title_v.chars().count() > 20 {
        emit_json(&serde_json::json!({"ok": false, "msg": "标题不能超过 20 个字"}));
        return 2;
    }
    let Some(text_v) = text.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        emit_json(&serde_json::json!({"ok": false, "msg": "正文不能为空：--text <正文>"}));
        return 2;
    };
    if text_v.chars().count() > 1000 {
        emit_json(&serde_json::json!({"ok": false, "msg": "正文不能超过 1000 字"}));
        return 2;
    }
    if imgs.is_empty() {
        emit_json(&serde_json::json!({"ok": false, "msg": "图文笔记至少需要 1 张图片：--img <本地图片路径>"}));
        return 2;
    }
    for f in &imgs {
        if std::fs::metadata(f).map(|m| m.is_file()).unwrap_or(false) == false {
            emit_json(&serde_json::json!({"ok": false, "msg": format!("图片文件不存在：{f}")}));
            return 2;
        }
    }

    let privacy_type: u8 = if is_private { 1 } else { 0 };

    if !has_yes {
        let image_info_preview: Vec<serde_json::Value> = imgs.iter().map(|p| {
            let dim = std::fs::read(p).ok().and_then(|b| xhs_cli::creator::image_size(&b));
            serde_json::json!({ "local_path": p, "width": dim.map(|d| d.0), "height": dim.map(|d| d.1), "file_id": "（上传后填充）" })
        }).collect();
        let desc_preview = if topics.is_empty() { text_v.to_string() } else { format!("{} {}", text_v, topics.iter().map(|t| format!("#{t}[话题]#")).collect::<Vec<_>>().join(" ")) };
        emit_json(&serde_json::json!({
            "ok": true,
            "dry_run": true,
            "action": "post",
            "title": title_v,
            "desc": desc_preview,
            "common": { "type": "normal", "privacy_info": { "type": privacy_type } },
            "image_info": image_info_preview,
            "local_images": imgs,
            "topics": topics,
            "privacy_type": privacy_type,
            "warning": xhs_cli::creator::risk_warning(&format!("{title_v} {text_v}")),
            "msg": "预览：未上传图片、未发布；确认无误后加 --yes 才会按【话题查询 → 图片上传 → 发布】顺序执行"
        }));
        return 0;
    }

    let env = std::env::var("XHS_HOME").ok();
    let mut session = match xhs_cli::session::build_session(env.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            emit_json(&serde_json::json!({"ok": false, "msg": e}));
            return 1;
        }
    };
    // 若 session 缺 user_id，跑只读 bootstrap 获取（写请求前确认会话可用）
    if let Err(e) = xhs_cli::session::bootstrap_typed(&mut session).await {
        emit_json(&serde_json::json!({"ok": false, "stage": "session_check", "msg": e.message, "verify_type": e.verify_type, "verify_uuid": e.verify_uuid}));
        return xhs_cli::error::exit_code_of(&e);
    }

    let mut desc = text_v.to_string();
    for kw in &topics {
        match search_topic_name(&mut session, kw).await {
            Ok(Some((_, name))) => desc = format!("{desc} #{name}[话题]#"),
            Ok(None) => {}
            Err(e) => {
                let code = exit_code_of(&e);
                emit_json(&serde_json::json!({"ok": false, "stage": "topic", "msg": e.message}));
                return code;
            }
        }
    }

    let mut uploaded = Vec::new();
    for f in &imgs {
        match upload_one_image(&mut session, std::path::Path::new(f)).await {
            Ok(u) => uploaded.push((u.file_id, u.width, u.height, u.mime, u.file_size)),
            Err(e) => {
                let code = exit_code_of(&e);
                emit_json(&serde_json::json!({"ok": false, "stage": "upload", "msg": e.message, "note_published": false}));
                return code;
            }
        }
    }

    let payload = build_post_payload(title_v, &desc, &uploaded, privacy_type, None);
    match post_note_typed(&mut session, &payload).await {
        Ok(v) => {
            emit_json(&serde_json::json!({
                "ok": true,
                "dry_run": false,
                "action": "post",
                "warning": xhs_cli::creator::risk_warning(&format!("{title_v} {desc}")),
                "result": v,
                "tip": "笔记发布请求已提交一次；平台可能存在审核，请稍后人工确认公开状态，切勿重复发布"
            }));
            0
        }
        Err(e) => {
            let code = exit_code_of(&e);
            emit_json(&serde_json::json!({
                "ok": false,
                "stage": "publish",
                "msg": e.message,
                "verify_type": e.verify_type,
                "verify_uuid": e.verify_uuid,
                "tip": "发布接口绝不自动重试，请稍后人工检查是否已发出或处于审核"
            }));
            code
        }
    }
}

fn cmd_import_cookie(env: Option<&str>, argv: &[String]) -> i32 {
    use std::io::Read;
    let arg_ck = argv.iter().skip(2).find(|a| !a.starts_with("--")).cloned();
    let ck = arg_ck.or_else(|| {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).ok().map(|_| s.trim().to_string())
    }).unwrap_or_default();
    if !ck.contains("a1=") {
        emit_json(&serde_json::json!({"ok": false, "msg": "cookie 中必须包含 a1= 字段（如 'a1=xxx; web_session=yyy'）"}));
        return 2;
    }
    let home = xhs_cli::config::resolve_paths(env);
    std::fs::create_dir_all(&home.root.join("bin")).ok();
    let items: Vec<serde_json::Value> = ck.split(';').filter_map(|part| {
        let mut kv = part.trim().splitn(2, '=');
        let k = kv.next()?.trim();
        let v = kv.next()?.trim();
        if k.is_empty() { return None; }
        Some(serde_json::json!({"name": k, "value": v}))
    }).collect();
    let existing = xhs_cli::config::read_cookies(&home.cookie).unwrap_or_default();
    let mut merged: Vec<serde_json::Value> = existing.into_iter()
        .filter(|c| !items.iter().any(|n| n.get("name") == Some(&serde_json::Value::String(c.name.clone()))))
        .map(|c| serde_json::json!({"name": c.name, "value": c.value}))
        .collect();
    merged.extend(items);
    let wrapped = serde_json::json!({"cookies": merged}).to_string();
    match std::fs::write(&home.cookie, wrapped) {
        Ok(_) => {
            emit_json(&serde_json::json!({"ok": true, "msg": "cookie 已写入 cookies.json"}));
            0
        }
        Err(e) => {
            emit_json(&serde_json::json!({"ok": false, "msg": format!("写入失败：{e}")}));
            1
        }
    }
}
