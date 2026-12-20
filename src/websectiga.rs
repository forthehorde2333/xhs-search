//! websectiga：用 rquickjs 在纯 JS 伪造浏览器环境里执行平台下发的脚本。
//!
//! 对应参考实现 `websectiga_cli.js` + `websectiga_env.js`；纯 JS shim 位于
//! `assets/websectiga_env.js` 与 `assets/websectiga_runner.js`。

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, Context, Runtime};

const ENV_JS: &str = include_str!("../assets/websectiga_env.js");
const RUNNER_JS: &str = include_str!("../assets/websectiga_runner.js");
const DEFAULT_TIMEOUT_MS: u64 = 10_000;

/// 校验 websectiga 必须是 64 位小写 hex。
pub fn is_valid_websectiga(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn check_script(script_code: &str) -> Result<(), String> {
    if script_code.len() < 1000 {
        return Err("invalid scripting JSVMP code".to_string());
    }
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"\w+\(\)\(window,\{").expect("valid regex"));
    if !re.is_match(script_code) {
        return Err("invalid scripting JSVMP code".to_string());
    }
    Ok(())
}

/// 执行服务端下发的 scripting 程序并返回 websectiga。
pub fn generate_websectiga(
    script_code: &str,
    user_agent: &str,
    platform: &str,
    page_url: &str,
) -> Result<String, String> {
    generate_websectiga_with_timeout(script_code, user_agent, platform, page_url, DEFAULT_TIMEOUT_MS)
}

/// 带超时上限的 websectiga 执行。
pub fn generate_websectiga_with_timeout(
    script_code: &str,
    user_agent: &str,
    platform: &str,
    page_url: &str,
    timeout_ms: u64,
) -> Result<String, String> {
    check_script(script_code)?;
    let user_agent = if user_agent.is_empty() {
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36"
    } else {
        user_agent
    };
    let platform = if platform.is_empty() { "Win32" } else { platform };
    let page_url = if page_url.is_empty() {
        "https://www.xiaohongshu.com/explore?channel_id=homefeed_recommend"
    } else {
        page_url
    };
    let rt = Runtime::new().map_err(|e| format!("websectiga runtime init failed: {e}"))?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(1));
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
    let ctx = Context::full(&rt).map_err(|e| format!("websectiga context init failed: {e}"))?;
    let result = ctx.with(|ctx| {
        let input = serde_json::json!({
            "code": script_code,
            "userAgent": user_agent,
            "platform": platform,
            "pageUrl": page_url,
        });
        let input_json = serde_json::to_string(&input).map_err(|e| format!("input serialize: {e}"))?;
        let setup = format!(
            "globalThis.__INPUT__ = JSON.parse({});\n{}",
            serde_json::to_string(&input_json).map_err(|e| format!("input quote: {e}"))?,
            ENV_JS
        );
        ctx.eval::<(), _>(setup)
            .catch(&ctx)
            .map_err(|e| format!("websectiga env eval failed: {}", e.to_string()))?;
        ctx.eval::<(), _>(RUNNER_JS)
            .catch(&ctx)
            .map_err(|e| format!("websectiga runner failed: {}", e.to_string()))?;
        let source: String = ctx
            .eval::<String, _>("__WEBSECTIGA_SOURCE__")
            .catch(&ctx)
            .map_err(|e| format!("websectiga source read failed: {}", e.to_string()))?;
        ctx.eval::<(), _>(source)
            .catch(&ctx)
            .map_err(|e| format!("websectiga script failed: {}", e.to_string()))?;
        let token: String = ctx
            .eval::<String, _>("__WEBSECTIGA_GET_RESULT__()")
            .catch(&ctx)
            .map_err(|e| format!("websectiga result read failed: {}", e.to_string()))?;
        Ok::<String, String>(token)
    });
    let token = result?;
    if !is_valid_websectiga(&token) {
        let preview: String = token.chars().take(8).collect();
        return Err(format!(
            "websectiga runtime output invalid (len={}, prefix={preview}...)",
            token.len()
        ));
    }
    Ok(token)
}
