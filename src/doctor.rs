//! `doctor` 一键只读体检：默认零网络，绝不打印任何 cookie 值。

use serde_json::Value;

use crate::config::{CookiePair, read_cookies, resolve_paths};
use crate::error::exit_code_of;
use crate::session::{bootstrap_typed, build_session};

pub struct DoctorOptions {
    pub check_network: bool,
    pub json: bool,
}

fn check_home_writable(root: &std::path::Path) -> bool {
    if std::fs::create_dir_all(root).is_err() {
        return false;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let probe = root.join(format!(".doctor-probe-{}-{nanos}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(mut f) => {
            use std::io::Write as _;
            let wrote = f.write_all(b"ok").is_ok();
            drop(f);
            let _ = std::fs::remove_file(&probe);
            wrote
        }
        Err(_) => false,
    }
}

/// 网络探针失败摘要：仅按错误类型与业务 code 输出固定文案，绝不透传服务端消息原文。
fn probe_error_msg(e: &crate::error::ApiError) -> String {
    use crate::error::ErrorKind;
    let label = match e.kind {
        ErrorKind::RiskBlocked => "探针遇到风控拦截",
        ErrorKind::LoginExpired | ErrorKind::NotLoggedIn => "探针登录已过期",
        ErrorKind::Business => "探针网络或业务失败",
    };
    match e.code {
        Some(code) => format!("{label}（code={code}）"),
        None => label.to_string(),
    }
}

/// 执行体检，打印 JSON（json=true）或人类可读文本，返回进程退出码。
pub async fn cmd_doctor(env: Option<&str>, opts: DoctorOptions) -> i32 {
    let paths = resolve_paths(env);
    let home_writable = check_home_writable(&paths.root);
    let cookie_file_exists = paths.cookie.is_file();
    let cookies_res = read_cookies(&paths.cookie);
    let cookie_readable = cookies_res.is_ok();
    let cookies: Vec<CookiePair> = cookies_res.unwrap_or_default();

    let has_non_empty = |name: &str| {
        cookies.iter().any(|c| c.name == name && !c.value.trim().is_empty())
    };
    let has_a1 = has_non_empty("a1");
    let has_web_session = has_non_empty("web_session");
    let has_gid = has_non_empty("gid");
    // 与 session.rs 的 fingerprint_ready 判定保持一致：gid 非空。
    let fingerprint_ready = has_gid;
    let cookie_count = cookies.len();

    let mut warnings: Vec<String> = Vec::new();
    if !cookie_file_exists {
        warnings.push("未找到 cookies.json，请先登录或导入 cookie".to_string());
    } else if !cookie_readable {
        warnings.push("cookies.json 无法读取或格式不合法，请检查文件内容".to_string());
    }
    if !home_writable {
        warnings.push("XHS_HOME 目录不可写，登录/签名状态无法持久化".to_string());
    }
    if !has_a1 {
        warnings.push("缺少 a1 cookie，签名请求无法执行".to_string());
    }
    if !has_gid {
        warnings.push("缺少 gid cookie（fingerprint_ready=false）：当前 x-s 签名仅支持 mns0301，写命令与签名请求会失败，请重新登录或补全 cookie".to_string());
    }
    if !has_web_session {
        warnings.push("缺少 web_session 登录态，写命令不可用".to_string());
    }

    // 网络探针（仅 --check-network 显式开启；build_session 本身纯本地不发请求）。
    let network: Option<(bool, i32, String)> = if opts.check_network {
        if !has_a1 || !cookie_readable {
            Some((false, 1, "本地 cookie 不可用（缺 a1 或 cookies.json 不可读），未发起网络探针".to_string()))
        } else {
            match build_session(env) {
                Ok(mut s) => match bootstrap_typed(&mut s).await {
                    Ok(()) if s.user_id.as_deref().map(|u| !u.is_empty()).unwrap_or(false) => {
                        Some((true, 0, "网络探针通过：user/me 返回有效登录态".to_string()))
                    }
                    Ok(()) => {
                        Some((false, 3, "会话已失效：未返回 user_id，请重新登录".to_string()))
                    }
                    Err(e) => {
                        let code = exit_code_of(&e);
                        Some((false, code, probe_error_msg(&e)))
                    }
                },
                Err(_) => Some((false, 1, "本地会话构造失败（未发起网络探针）".to_string())),
            }
        }
    } else {
        None
    };

    let local_fatal = !home_writable || !cookie_file_exists || !cookie_readable || !has_a1;
    let network_failed = network.as_ref().map(|(ok, _, _)| !*ok).unwrap_or(false);
    let ok = !local_fatal && !network_failed;
    let exit_code = if local_fatal {
        1
    } else if let Some((_, code, _)) = &network {
        if *code != 0 { *code } else { 0 }
    } else {
        0
    };

    let warnings_clean = warnings;

    if opts.json {
        let network_json = match &network {
            Some((nok, ncode, nmsg)) => serde_json::json!({
                "ok": nok,
                "exit_code": ncode,
                "msg": nmsg,
            }),
            None => Value::Null,
        };
        let value = serde_json::json!({
            "ok": ok,
            "version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "home": paths.root.display().to_string(),
            "home_writable": home_writable,
            "cookie_file_exists": cookie_file_exists,
            "cookie_readable": cookie_readable,
            "cookie_count": cookie_count,
            "has_a1": has_a1,
            "has_web_session": has_web_session,
            "has_gid": has_gid,
            "fingerprint_ready": fingerprint_ready,
            "warnings": warnings_clean,
            "network": network_json,
        });
        match serde_json::to_string(&value) {
            Ok(s) => println!("{s}"),
            Err(e) => println!("{{\"ok\":false,\"msg\":\"JSON 序列化失败: {e}\"}}"),
        }
    } else {
        println!("xhs-cli doctor v{}", env!("CARGO_PKG_VERSION"));
        println!("  平台: {} ({})", std::env::consts::OS, std::env::consts::ARCH);
        println!("  XHS_HOME: {} (可写: {})", paths.root.display(), if home_writable { "是" } else { "否" });
        println!("  cookies.json: 存在={} 可读={} 条目数={}", if cookie_file_exists { "是" } else { "否" }, if cookie_readable { "是" } else { "否" }, cookie_count);
        println!("  a1: {}  web_session: {}  gid: {}  fingerprint_ready: {}",
            if has_a1 { "存在" } else { "缺失" },
            if has_web_session { "存在" } else { "缺失" },
            if has_gid { "存在" } else { "缺失" },
            if fingerprint_ready { "true" } else { "false" });
        match &network {
            Some((nok, ncode, nmsg)) => println!("  网络探针: ok={} exit_code={} msg={}", nok, ncode, nmsg),
            None => println!("  网络探针: 未启用（使用 --check-network 开启）"),
        }
        if warnings_clean.is_empty() {
            println!("体检结论: 正常");
        } else {
            println!("警告与建议:");
            for w in &warnings_clean {
                println!("  - {w}");
            }
        }
    }

    exit_code
}
