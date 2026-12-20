//! ds 接口 getdss() 拉取与缓存（_dsl 时间戳锚点）。

use std::sync::OnceLock;
use std::time::Duration;

use crate::http;
use crate::session::Session;
use crate::state::{self, now_ms};

const DS_URL: &str = "https://as.xiaohongshu.com/api/sec/v1/ds?appId=xhs-pc-web";
const DS_TTL_MS: u64 = 300_000;
const DS_TIMEOUT: Duration = Duration::from_secs(8);
const DS_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/152.0.0.0 Safari/537.36";

/// 从 ds 脚本里提取 getdss() 返回的 13 位时间戳。
pub fn extract_dsl(script: &str) -> Option<String> {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"function\s+getdss\s*\(\s*\)\s*\{\s*return\s+'(\d+)'")
            .expect("invalid getdss regex")
    });
    re.captures(script)
        .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
}

/// 用指定客户端 GET ds 接口并提取 getdss() 值（供登录链路无 session 状态时使用）。
pub fn fetch_dsl_with_client(client: &wreq::Client) -> Result<String, String> {
    let headers = vec![
        ("user-agent".to_string(), DS_UA.to_string()),
        (
            "referer".to_string(),
            "https://www.xiaohongshu.com/".to_string(),
        ),
        ("accept".to_string(), "*/*".to_string()),
    ];
    let raw = http::block_on(http::send_request(
        client,
        "GET",
        DS_URL,
        &headers,
        None,
        Some(DS_TIMEOUT),
    ))?;
    if raw.status < 200 || raw.status >= 300 {
        return Err(format!("ds 接口 HTTP {}", raw.status));
    }
    extract_dsl(&raw.body).ok_or_else(|| "ds 响应未匹配 getdss() 模式".to_string())
}

fn fetch_dsl(session: &Session) -> Result<String, String> {
    let client = session.client.clone();
    fetch_dsl_with_client(&client)
}

/// 返回 dsl_pair（dsllt;dsl）。dsl 未取或过期时拉取 ds 接口；
/// 拉取失败时若已有旧 dsl 则复用旧值，否则返回 Err。
pub fn ds_pair(session: &mut Session) -> Result<String, String> {
    let now = now_ms();
    let fresh = session
        .dsllt
        .map(|t| now.saturating_sub(t) < DS_TTL_MS)
        .unwrap_or(false);
    if let Some(old_dsl) = session.dsl.clone() {
        if fresh {
            return state::dsl_pair(session.dsllt, &old_dsl);
        }
        if session.dsllt.is_none() {
            return state::dsl_pair(None, &old_dsl);
        }
        match fetch_dsl(session) {
            Ok(new_dsl) => {
                session.dsl = Some(new_dsl.clone());
                session.dsllt = Some(now);
                state::dsl_pair(Some(now), &new_dsl)
            }
            Err(_) => state::dsl_pair(session.dsllt, &old_dsl),
        }
    } else {
        let new_dsl = fetch_dsl(session)?;
        session.dsl = Some(new_dsl.clone());
        session.dsllt = Some(now);
        state::dsl_pair(Some(now), &new_dsl)
    }
}
