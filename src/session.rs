//! 会话状态：cookies、host cookies、签名上下文与 bootstrap。

use std::collections::HashMap;

use crate::config::{CookiePair, Paths, cookie_header, read_cookies, resolve_paths};
use crate::http;
use crate::sign::b1::B1Options;
use crate::sign::state::b1_reference;
use crate::state::{self, now_ms};

/// 携带签名材料与会话状态的客户端会话。
pub struct Session {
    pub home: Paths,
    pub cookies: Vec<CookiePair>,
    pub host_cookies: HashMap<String, Vec<CookiePair>>,
    pub user_id: Option<String>,
    pub loadts: u64,
    pub web_build: String,
    pub sign_version: String,
    pub platform: String,
    pub app_id: String,
    pub user_agent: String,
    pub sec_ch_ua: String,
    pub seq: u32,
    pub sign_count: u32,
    pub fingerprint_ready: bool,
    pub b1_state: B1Options,
    pub dsl: Option<String>,
    pub dsllt: Option<u64>,
    pub web_ssk: Option<String>,
    pub client: wreq::Client,
}

const DEFAULT_HOST: &str = "edith.xiaohongshu.com";

fn find_cookie<'a>(cookies: &'a [CookiePair], name: &str) -> Option<&'a str> {
    cookies
        .iter()
        .find(|c| c.name == name)
        .map(|c| c.value.as_str())
}

fn normalize_host(host: &str) -> String {
    let h = host.trim().to_ascii_lowercase();
    h.strip_prefix('.').unwrap_or(&h).to_string()
}

/// 读 cookies 并构造 Session。
pub fn build_session(env: Option<&str>) -> Result<Session, String> {
    let home = resolve_paths(env);
    let mut cookies = read_cookies(&home.cookie)?;
    let a1 = find_cookie(&cookies, "a1")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "cookies 里缺 a1".to_string())?;
    let _ = a1;

    let loadts = find_cookie(&cookies, "loadts")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or_else(now_ms);
    let web_build = find_cookie(&cookies, "webBuild")
        .filter(|v| !v.is_empty())
        .map(|v| v.to_string())
        .unwrap_or_else(|| state::DEFAULT_WEB_BUILD.to_string());
    let release = state::release_for_web_build(&web_build);
    let fingerprint_ready = find_cookie(&cookies, "gid")
        .map(|v| !v.is_empty())
        .unwrap_or(false);

    // acw_tc 是 host-only cookie，移出扁平表进 host 表。
    let mut host_cookies: HashMap<String, Vec<CookiePair>> = HashMap::new();
    let mut flat = Vec::with_capacity(cookies.len());
    for c in cookies.drain(..) {
        if c.name == "acw_tc" {
            host_cookies
                .entry(DEFAULT_HOST.to_string())
                .or_default()
                .push(c);
        } else {
            flat.push(c);
        }
    }
    cookies = flat;

    let b1_state = b1_reference(loadts);
    let client = http::build_client()?;

    Ok(Session {
        home,
        cookies,
        host_cookies,
        user_id: None,
        loadts,
        web_build: release.web_build,
        sign_version: release.sign_version,
        platform: release.platform,
        app_id: release.app_id,
        user_agent: release.user_agent,
        sec_ch_ua: release.sec_ch_ua,
        seq: 0,
        sign_count: 0,
        fingerprint_ready,
        b1_state,
        dsl: None,
        dsllt: None,
        web_ssk: None,
        client,
    })
}

impl Session {
    /// 扁平 cookie 列表（保序）。
    pub fn cookie_map(&self) -> Vec<CookiePair> {
        self.cookies.clone()
    }

    /// 供浏览器 JS/签名使用的 document.cookie 视图（过滤隐藏项）。
    pub fn document_cookie(&self) -> String {
        const HIDDEN: [&str; 7] = [
            "acw_tc",
            "web_session",
            "secure_session",
            "id_token",
            "customer-sso-sid",
            "access-token-creator.xiaohongshu.com",
            "galaxy_creator_session_id",
        ];
        let visible: Vec<CookiePair> = self
            .cookies
            .iter()
            .filter(|c| !HIDDEN.contains(&c.name.as_str()))
            .cloned()
            .collect();
        cookie_header(&visible)
    }

    /// 共享在前、host 表在后；host 规范化为小写、去首点、trim。
    pub fn host_cookie_list(&self, host: &str, shared: &[CookiePair]) -> Vec<CookiePair> {
        let key = normalize_host(host);
        let mut out = shared.to_vec();
        if let Some(list) = self.host_cookies.get(&key) {
            out.extend(list.iter().cloned());
        }
        out
    }
}

/// 合并响应 Set-Cookie：acw_tc 入 host 表，其余入扁平表（保序，已存在原地更新）。
pub fn merge_response_cookies(session: &mut Session, resp_cookies: &[(String, String)], host: &str) {
    let key = normalize_host(host);
    for (name, value) in resp_cookies {
        if name == "acw_tc" {
            session.cookies.retain(|c| c.name != "acw_tc");
            let list = session.host_cookies.entry(key.clone()).or_default();
            if let Some(existing) = list.iter_mut().find(|c| &c.name == name) {
                existing.value = value.clone();
            } else {
                list.push(CookiePair {
                    name: name.clone(),
                    value: value.clone(),
                });
            }
        } else if let Some(existing) = session.cookies.iter_mut().find(|c| &c.name == name) {
            existing.value = value.clone();
        } else {
            session.cookies.push(CookiePair {
                name: name.clone(),
                value: value.clone(),
            });
        }
    }
}

/// 带错误类型的会话检查（写操作前使用：461/471/300012→5，-100→3）。
pub async fn bootstrap_typed(session: &mut Session) -> Result<(), crate::error::ApiError> {
    let v = http::get_api_typed(session, "/api/sns/web/v2/user/me").await?;
    let uid = v
        .pointer("/data/user_id")
        .and_then(|x| x.as_str())
        .unwrap_or("");
    if uid.is_empty() {
        return Err(crate::error::ApiError {
            kind: crate::error::ErrorKind::LoginExpired,
            code: Some(-100),
            message: "会话已失效：user/me 未返回 user_id，请重新登录".to_string(),
            verify_type: None,
            verify_uuid: None,
        });
    }
    session.user_id = Some(uid.to_string());
    Ok(())
}

/// 调 user/me 写入 user_id（xy-direction 与登录态依赖它）。
pub async fn bootstrap(session: &mut Session) -> Result<(), String> {
    let v = http::get_json_async(session, "/api/sns/web/v2/user/me").await?;
    let uid = v
        .get("data")
        .and_then(|d| d.get("user_id"))
        .and_then(|x| x.as_str())
        .unwrap_or("");
    if uid.is_empty() {
        return Err("bootstrap: user/me 未返回 user_id".to_string());
    }
    session.user_id = Some(uid.to_string());
    Ok(())
}
