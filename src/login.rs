//! PC 手机验证码登录链路：导航初始化 → security 冷启动 → websectiga →
//! activate/webprofile → send_code → check_code/login/user_me → cookies.json。
//!
//! 对齐参考实现 `XHSLoginApi`（xhs_pc_login_apis.py）与 CLI 契约 `xhs-login.py`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use indexmap::IndexMap;
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::{CookiePair, Paths, cookie_header, resolve_paths};
use crate::crypto::a1::{generate_a1, web_id};
use crate::crypto::ssk::{accept_ssk, create_handshake, SERVER_PUBLIC_KEY};
use crate::ds;
use crate::headers::host_of_url;
use crate::http::{self, RawResponse};
use crate::profile::{generate_profile_data, normalize_ets_timestamp, profile_data_options};
use crate::session::{Session, merge_response_cookies};
use crate::sign::mns::{PackInput, sign_mns0101, sign_mns0201, sign_mns0301};
use crate::sign::state::{b1_reference, b1_reference_named};
use crate::sign::xs::{XsOptions, encode_xs};
use crate::sign::xs_common::{XsCommonOptions, xs_common};
use crate::signcfg::REFERENCE_PROFILE_JSON;
use crate::state::{self, login_mns_profile, mns_stage_material, now_ms};
use crate::websectiga::generate_websectiga;

const BASE_URL: &str = "https://edith.xiaohongshu.com";
const AS_URL: &str = "https://as.xiaohongshu.com";
const WEB_URL: &str = "https://www.xiaohongshu.com";
const HOME_URL: &str = "https://www.xiaohongshu.com/explore";
const SEM_URL: &str = "https://pages.xiaohongshu.com";
const ACCEPT_LANGUAGE: &str = "zh-CN,zh;q=0.9";
const ACCEPT: &str = "application/json, text/plain, */*";
const ACCEPT_ENCODING: &str = "gzip, deflate, br, zstd";
const CONTENT_TYPE: &str = "application/json;charset=UTF-8";
const ORIGIN: &str = "https://www.xiaohongshu.com";
const REFERER: &str = "https://www.xiaohongshu.com/";
const PRIORITY: &str = "u=1, i";
const NAV_ACCEPT: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7";
const PENDING_FILE: &str = ".pending_login.json";
const LOGIN_DS_TTL_MS: u64 = 900_000;

const NAVIGATION_ORDER: [&str; 14] = [
    "upgrade-insecure-requests", "user-agent", "sec-ch-ua", "sec-ch-ua-mobile",
    "sec-ch-ua-platform", "accept", "accept-encoding", "accept-language", "cookie",
    "priority", "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site", "sec-fetch-user",
];
const HONEYPOT_ORDER: [&str; 15] = [
    "sec-ch-ua-platform", "referer", "user-agent", "accept", "sec-ch-ua",
    "content-type", "sec-ch-ua-mobile", "accept-encoding", "accept-language", "cookie",
    "origin", "priority", "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site",
];
const SECURITY_ORDER: [&str; 18] = [
    "sec-ch-ua-platform", "referer", "sec-ch-ua", "sec-ch-ua-mobile", "x-t",
    "x-s-common", "user-agent", "accept", "content-type", "x-s", "accept-encoding",
    "accept-language", "cookie", "origin", "priority", "sec-fetch-dest",
    "sec-fetch-mode", "sec-fetch-site",
];
const SEM_ORDER: [&str; 17] = [
    "sec-ch-ua-platform", "referer", "sec-ch-ua", "sec-ch-ua-mobile", "x-t",
    "x-s-common", "user-agent", "accept", "content-type", "x-s", "accept-encoding",
    "accept-language", "origin", "priority", "sec-fetch-dest", "sec-fetch-mode",
    "sec-fetch-site",
];
const SIGNED_POST_ORDER: [&str; 20] = [
    "sec-ch-ua-platform", "referer", "sec-ch-ua", "x-xray-traceid", "sec-ch-ua-mobile",
    "x-t", "x-b3-traceid", "x-s-common", "user-agent", "accept", "content-type", "x-s",
    "accept-encoding", "accept-language", "cookie", "origin", "priority",
    "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site",
];
const SIGNED_GET_ORDER: [&str; 19] = [
    "sec-ch-ua-platform", "referer", "sec-ch-ua", "x-xray-traceid", "sec-ch-ua-mobile",
    "x-t", "x-b3-traceid", "x-s-common", "user-agent", "accept", "x-s",
    "accept-encoding", "accept-language", "cookie", "origin", "priority",
    "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site",
];

/// 登录过程中暂存的待验证会话（`$XHS_HOME/bin/.pending_login.json`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingLogin {
    pub phone: String,
    pub cookies: IndexMap<String, String>,
}

/// 读写 pending 文件。
pub fn pending_path(paths: &Paths) -> PathBuf {
    paths.root.join("bin").join(PENDING_FILE)
}

pub fn read_pending(path: &Path) -> Result<Option<PendingLogin>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let v: PendingLogin = serde_json::from_str(&text)
                .map_err(|e| format!("pending login 解析失败: {e}"))?;
            Ok(Some(v))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("读取 pending login 失败: {e}")),
    }
}

pub fn write_pending(path: &Path, pending: &PendingLogin) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建 pending login 目录失败: {e}"))?;
    }
    let text = serde_json::to_string(pending).map_err(|e| format!("序列化 pending login 失败: {e}"))?;
    std::fs::write(path, text).map_err(|e| format!("写入 pending login 失败: {e}"))
}

/// 写回 `cookies.json`：等价 Python `json.dump(..., ensure_ascii=False, indent=1)`。
pub fn serialize_cookies_json(cookies: &[(String, String)]) -> Result<String, String> {
    #[derive(Serialize)]
    struct Entry<'a> {
        name: &'a str,
        value: &'a str,
    }
    #[derive(Serialize)]
    struct Root<'a> {
        cookies: Vec<Entry<'a>>,
    }
    let entries: Vec<Entry<'_>> = cookies
        .iter()
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, value)| Entry { name, value })
        .collect();
    let root = Root { cookies: entries };
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    root.serialize(&mut ser).map_err(|e| format!("序列化 cookies.json 失败: {e}"))?;
    String::from_utf8(buf).map_err(|e| format!("cookies.json UTF-8 编码失败: {e}"))
}

/// user/me 是否严格为正式会话（`data.guest === false`）。
pub fn map_user_me_guest(v: &Value) -> bool {
    v.get("data")
        .and_then(|d| d.get("guest"))
        .and_then(|g| g.as_bool())
        == Some(false)
}

fn header_order(kind: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match kind {
        "honeypot" => (&HONEYPOT_ORDER, &[]),
        "security" => (&SECURITY_ORDER, &[]),
        "sem" => (&SEM_ORDER, &[]),
        "get" => (&SIGNED_GET_ORDER, &[]),
        "navigation" => (&NAVIGATION_ORDER, &["cookie"]),
        _ => (&SIGNED_POST_ORDER, &[]),
    }
}

/// 对齐 Python `ordered_wire_headers` + `build_pc_login_headers`：
/// 统一小写键、自动补 `accept-encoding`、按 kind 排序并注入 cookie。
pub fn build_login_headers(
    headers: &[(String, String)],
    cookies: Option<&str>,
    kind: &str,
) -> Result<Vec<(String, String)>, String> {
    let mut values: IndexMap<String, String> = IndexMap::new();
    for (k, v) in headers {
        let key = k.to_ascii_lowercase();
        if key == "authority" {
            continue;
        }
        values.insert(key, v.clone());
    }
    values
        .entry("accept-encoding".to_string())
        .or_insert_with(|| ACCEPT_ENCODING.to_string());
    let cookie = cookies.unwrap_or("");
    if cookie.is_empty() {
        values.shift_remove("cookie");
    } else {
        values.insert("cookie".to_string(), cookie.to_string());
    }
    let (base_order, optional) = header_order(kind);
    let mut order: Vec<&str> = base_order.to_vec();
    if !values.contains_key("content-type") {
        order.retain(|k| *k != "content-type");
    }
    let missing: Vec<&str> = order
        .iter()
        .copied()
        .filter(|k| !values.contains_key(*k) && !optional.contains(k))
        .collect();
    let mut unexpected: Vec<String> = values
        .keys()
        .filter(|k| !order.contains(&k.as_str()) && !optional.contains(&k.as_str()))
        .cloned()
        .collect();
    unexpected.sort();
    if !missing.is_empty() || !unexpected.is_empty() {
        return Err(format!(
            "wire header contract drifted: missing={missing:?}, unexpected={unexpected:?}"
        ));
    }
    let mut out: Vec<(String, String)> = Vec::with_capacity(order.len());
    for key in &order {
        if let Some(v) = values.get(*key) {
            out.push(((*key).to_string(), v.clone()));
        }
    }
    for key in optional {
        if !out.iter().any(|(k, _)| k == key) {
            if let Some(v) = values.get(*key) {
                out.push(((*key).to_string(), v.clone()));
            }
        }
    }
    Ok(out)
}

// ==================== 内部工具 ====================

fn truncate_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn md5_hex_of(s: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(s.as_bytes());
    let out = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for b in out {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

fn random_u32() -> u32 {
    let mut b = [0u8; 4];
    rand::fill(&mut b);
    u32::from_le_bytes(b)
}

fn random_u64() -> u64 {
    let mut b = [0u8; 8];
    rand::fill(&mut b);
    u64::from_le_bytes(b)
}

fn generate_b3_traceid() -> String {
    let mut out = String::with_capacity(16);
    for _ in 0..16 {
        let idx = (rand::random_range(0..16u32)) as usize;
        out.push(b"abcdef0123456789"[idx] as char);
    }
    out
}

fn generate_xray_traceid(now_ms: u64, seq: u32) -> String {
    let part1 = (now_ms.wrapping_shl(23) | ((seq as u64) & 0x7f_ffff)) & 0xffff_ffff_ffff_ffff;
    format!("{part1:016x}{:016x}", random_u64())
}

/// Python `urlencode`（quote_plus）等价实现，按传入顺序拼接。
fn urlencode_params(params: &[(&str, &str)]) -> String {
    fn quote_plus(s: &str) -> String {
        let mut out = String::new();
        for &b in s.as_bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                    out.push(b as char);
                }
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{:02X}", b)),
            }
        }
        out
    }
    params
        .iter()
        .map(|(k, v)| format!("{}={}", quote_plus(k), quote_plus(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn cookie_get(session: &Session, name: &str) -> Option<String> {
    cookie_get_from(&session.cookies, name)
}

fn cookie_set(session: &mut Session, name: &str, value: &str) {
    if let Some(c) = session.cookies.iter_mut().find(|c| c.name == name) {
        c.value = value.to_string();
    } else {
        session.cookies.push(CookiePair {
            name: name.to_string(),
            value: value.to_string(),
        });
    }
}

fn cookie_remove(session: &mut Session, name: &str) {
    session.cookies.retain(|c| c.name != name);
}

fn wire_cookie_for_url(session: &Session, url: &str) -> String {
    let host = host_of_url(url);
    let shared = session.cookie_map();
    cookie_header(&session.host_cookie_list(&host, &shared))
}

fn json_compact(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string())
}

fn parse_response_json(raw: &RawResponse, what: &str) -> Result<Value, String> {
    serde_json::from_str(&raw.body).map_err(|e| {
        format!(
            "{what} JSON 解析失败: {e}; status={}; body={}",
            raw.status,
            truncate_chars(&raw.body, 200)
        )
    })
}

fn resp_ok(status: u16) -> bool {
    (200..300).contains(&status)
}

fn reference_release() -> Value {
    let v: Value = serde_json::from_str(REFERENCE_PROFILE_JSON).expect("invalid reference_profile.json");
    v.get("release").cloned().unwrap_or_else(|| json!({}))
}

fn release_str(key: &str, fallback: &str) -> String {
    reference_release()
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or(fallback)
        .to_string()
}

/// 构造登录用的空 Session（不带 cookies 文件），供 send/verify 内部使用。
fn new_login_session(env: Option<&str>, cookies: Vec<CookiePair>, loadts: u64, web_build: &str, fingerprint_ready: bool) -> Result<Session, String> {
    let home = resolve_paths(env);
    let release = state::release_for_web_build(web_build);
    let b1_state = b1_reference(loadts);
    let client = http::build_client()?;
    Ok(Session {
        home,
        cookies,
        host_cookies: HashMap::new(),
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

/// 登录链路上下文（对应 Python XHSLoginApi 的可变状态）。
struct LoginCtx {
    session: Session,
    login_b1: Option<String>,
    profile_data: Option<String>,
    webprofile_reported: bool,
    tiga_updated: bool,
}

impl LoginCtx {
    fn new(session: Session) -> Self {
        LoginCtx {
            session,
            login_b1: None,
            profile_data: None,
            webprofile_reported: false,
            tiga_updated: false,
        }
    }

    fn login_b1_value(&mut self) -> Result<String, String> {
        if let Some(v) = &self.login_b1 {
            return Ok(v.clone());
        }
        let loadts = self.session.loadts;
        let profile: Value = serde_json::from_str(REFERENCE_PROFILE_JSON).expect("invalid reference_profile.json");
        let gen_offset = profile
            .get("b1Profiles")
            .and_then(|v| v.get("login"))
            .and_then(|v| v.get("generatedAtOffsetMs"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let mut opts = b1_reference_named(loadts, "login")?;
        opts.now = loadts.saturating_add(gen_offset);
        let value = crate::sign::b1::generate_b1(&opts);
        self.login_b1 = Some(value.clone());
        Ok(value)
    }

    fn dsl_pair(&mut self, now: u64) -> Result<String, String> {
        if self.session.dsl.is_none() {
            let client = self.session.client.clone();
            let dsl = ds::fetch_dsl_with_client(&client)?;
            self.session.dsl = Some(dsl);
        }
        let dsl = self.session.dsl.clone().unwrap_or_default();
        if dsl.is_empty() {
            return Err("_dsl 为空".to_string());
        }
        if self.tiga_updated {
            let dsllt = match self.session.dsllt {
                Some(t) if now.saturating_sub(t) < LOGIN_DS_TTL_MS => t,
                _ => {
                    self.session.dsllt = Some(now);
                    now
                }
            };
            Ok(format!("{dsllt};{dsl}"))
        } else {
            Ok(format!("null;{dsl}"))
        }
    }

    fn resolve_material(&self, api: &str, tier: Option<&str>, mns_profile: Option<&str>) -> Result<(String, state::MnsStageMaterial), String> {
        let resolved = match tier {
            Some(t) => {
                if !matches!(t, "0101" | "0201" | "0301") {
                    return Err(format!("unsupported mns tier: {t}"));
                }
                t.to_string()
            }
            None => state::resolve_mns_tier(api, self.session.fingerprint_ready).to_string(),
        };
        if let Some(name) = mns_profile {
            let material = login_mns_profile(name)?;
            if material.tier != resolved {
                return Err(format!(
                    "PC MNS profile {name:?} tier mismatch: {} != {resolved}",
                    material.tier
                ));
            }
            Ok((resolved, material))
        } else {
            let material = mns_stage_material(&resolved)?;
            Ok((resolved, material))
        }
    }

    fn a1(&self) -> Result<String, String> {
        cookie_get(&self.session, "a1")
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "cookies 里缺 a1".to_string())
    }

    fn encode_x6_x7(&self, md5_full: &[u8], now: u64) -> Option<(Value, Value)> {
        let raw = self.session.web_ssk.as_ref()?;
        let parsed: Value = serde_json::from_str(raw).ok()?;
        let encoded = parsed.get(&self.session.app_id)?.as_str()?;
        if encoded.is_empty() {
            return None;
        }
        let secret = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
        if secret.len() < 32 {
            return None;
        }
        let nonce_val = ((now as u32).wrapping_add(random_u32())) as u32;
        let nonce = nonce_val.to_le_bytes();
        let mut h = sha1::Sha1::new();
        h.update(&secret);
        h.update(nonce);
        let digest = h.finalize();
        let mut enc_ssk = Vec::with_capacity(4 + digest.len() + (secret.len() - 32));
        enc_ssk.extend_from_slice(&nonce);
        enc_ssk.extend_from_slice(&digest);
        enc_ssk.extend_from_slice(&secret[32..]);
        let mut h2 = sha1::Sha1::new();
        h2.update(md5_full);
        h2.update(&enc_ssk);
        let sign = base64::engine::general_purpose::STANDARD.encode(h2.finalize());
        let enc = base64::engine::general_purpose::STANDARD.encode(&enc_ssk);
        let app = self.session.app_id.clone();
        Some((json!({ app.clone(): sign }), json!({ app: enc })))
    }

    /// 对应 `_signed_request_params`，返回有序头列表（未按 login 头序整理）与 body。
    fn signed_params(
        &mut self,
        api: &str,
        data: &str,
        method: &str,
        sec_domain: bool,
        tier: Option<&str>,
        include_trace_headers: bool,
        include_b1: Option<bool>,
        mns_profile: Option<&str>,
    ) -> Result<(Vec<(String, String)>, String), String> {
        let (resolved_tier, material) = self.resolve_material(api, tier, mns_profile)?;
        let is_get = method.eq_ignore_ascii_case("GET");
        let now = now_ms();
        self.session.seq = self.session.seq.wrapping_add(1);
        let seq = self.session.seq;
        let include_b1 = include_b1.unwrap_or_else(|| self.login_b1.is_some() || self.webprofile_reported);
        let b1 = if include_b1 { self.login_b1_value()? } else { String::new() };
        let dsl_pair = self.dsl_pair(now)?;
        let a1 = self.a1()?;
        let version = random_u32();
        let pack = PackInput {
            api: api.to_string(),
            data: data.to_string(),
            full_len: 0,
            a1: a1.clone(),
            app_id: self.session.app_id.clone(),
            device_tag: "a3".to_string(),
            version,
            ts: now,
            loadts: self.session.loadts,
            seq,
            env_const: material.env_const,
            env_fp_tail: material.env_fp_tail,
        };
        let x3 = match resolved_tier.as_str() {
            "0101" => sign_mns0101(&pack)?,
            "0201" => sign_mns0201(&pack)?,
            "0301" => sign_mns0301(&pack)?,
            other => return Err(format!("unsupported mns tier: {other}")),
        };
        let x4 = crate::sign::xs::x4_label(data);
        let md5_full_hex = md5_hex_of(&format!("{api}{data}"));
        let md5_full_bytes = {
            let mut out = Vec::with_capacity(16);
            for i in (0..32).step_by(2) {
                out.push(u8::from_str_radix(&md5_full_hex[i..i + 2], 16).unwrap_or(0));
            }
            out
        };
        let (x6, x7) = match self.encode_x6_x7(&md5_full_bytes, now) {
            Some((a, b)) => (Some(a), Some(b)),
            None => (None, None),
        };
        let xs_opts = XsOptions {
            sign_version: Some(self.session.sign_version.clone()),
            app_id: Some(self.session.app_id.clone()),
            platform: Some(self.session.platform.clone()),
            x5: Some(md5_full_hex),
            x6,
            x7,
        };
        let x_s = encode_xs(&x3, x4, &xs_opts);
        let xt = now.to_string();
        let common_opts = XsCommonOptions {
            b1b1: None,
            sign_version: Some(self.session.sign_version.clone()),
            platform: Some(self.session.platform.clone()),
            app_id: Some(self.session.app_id.clone()),
            web_build: Some(self.session.web_build.clone()),
            sign_count: Some(0),
        };
        let x_s_common = xs_common(&a1, &xt, &x_s, &dsl_pair, &b1, &common_opts);
        let b3 = generate_b3_traceid();
        let xray = generate_xray_traceid(now, seq);
        let ua = self.session.user_agent.clone();
        let sec_ch_ua = self.session.sec_ch_ua.clone();
        let mut headers: Vec<(String, String)> = Vec::new();
        if sec_domain {
            let mut push = |k: &str, v: &str| headers.push((k.to_string(), v.to_string()));
            push("sec-ch-ua-platform", "\"Windows\"");
            push("referer", REFERER);
            push("sec-ch-ua", &sec_ch_ua);
            push("sec-ch-ua-mobile", "?0");
            if include_trace_headers {
                push("x-b3-traceid", &b3);
                push("x-xray-traceid", &xray);
            }
            push("x-t", &xt);
            push("x-s-common", &x_s_common);
            push("user-agent", &ua);
            push("accept", ACCEPT);
            if !is_get {
                push("content-type", CONTENT_TYPE);
            }
            push("x-s", &x_s);
            push("accept-language", ACCEPT_LANGUAGE);
            push("origin", ORIGIN);
            push("priority", PRIORITY);
            push("sec-fetch-dest", "empty");
            push("sec-fetch-mode", "cors");
            push("sec-fetch-site", "same-site");
        } else {
            let mut push = |k: &str, v: &str| headers.push((k.to_string(), v.to_string()));
            push("referer", REFERER);
            push("x-t", &xt);
            push("x-s-common", &x_s_common);
            push("user-agent", &ua);
            push("accept", ACCEPT);
            push("x-s", &x_s);
            push("accept-language", ACCEPT_LANGUAGE);
            push("origin", ORIGIN);
            push("priority", PRIORITY);
            push("sec-fetch-dest", "empty");
            push("sec-fetch-mode", "cors");
            push("sec-fetch-site", "same-site");
            if include_trace_headers {
                push("x-xray-traceid", &xray);
                push("x-b3-traceid", &b3);
            }
            push("sec-ch-ua-platform", "\"Windows\"");
            push("sec-ch-ua", &sec_ch_ua);
            push("sec-ch-ua-mobile", "?0");
            if !is_get {
                push("content-type", CONTENT_TYPE);
            }
        }
        let body = if is_get { String::new() } else { data.to_string() };
        Ok((headers, body))
    }

    async fn merge_response(&mut self, raw: &RawResponse, url: &str) {
        if !raw.set_cookies.is_empty() {
            let host = host_of_url(url);
            merge_response_cookies(&mut self.session, &raw.set_cookies, &host);
        }
    }
}

fn build_common_headers() -> Vec<(String, String)> {
    let release = reference_release();
    let ua = release.get("userAgent").and_then(|v| v.as_str()).unwrap_or(state::DEFAULT_USER_AGENT);
    let sec_ch_ua = release.get("secChUa").and_then(|v| v.as_str()).unwrap_or(state::DEFAULT_SEC_CH_UA);
    vec![
        ("upgrade-insecure-requests".to_string(), "1".to_string()),
        ("user-agent".to_string(), ua.to_string()),
        ("sec-ch-ua".to_string(), sec_ch_ua.to_string()),
        ("sec-ch-ua-mobile".to_string(), "?0".to_string()),
        ("sec-ch-ua-platform".to_string(), "\"Windows\"".to_string()),
        ("accept".to_string(), NAV_ACCEPT.to_string()),
        ("accept-language".to_string(), ACCEPT_LANGUAGE.to_string()),
        ("priority".to_string(), "u=0, i".to_string()),
        ("sec-fetch-dest".to_string(), "document".to_string()),
        ("sec-fetch-mode".to_string(), "navigate".to_string()),
        ("sec-fetch-site".to_string(), "none".to_string()),
        ("sec-fetch-user".to_string(), "?1".to_string()),
    ]
}

impl LoginCtx {
    async fn initialize_navigation(&mut self) -> Result<(), String> {
        let client = http::build_client_no_redirect()?;
        let nav_headers = build_common_headers();
        let h1 = build_login_headers(&nav_headers, None, "navigation")?;
        let url1 = format!("{WEB_URL}/");
        let raw1 = http::send_request(&client, "GET", &url1, &h1, None, None).await?;
        self.merge_response(&raw1, &url1).await;
        let cookie = wire_cookie_for_url(&self.session, &url1);
        let h2 = build_login_headers(&nav_headers, Some(&cookie), "navigation")?;
        let raw2 = http::send_request(&client, "GET", HOME_URL, &h2, None, None).await?;
        self.merge_response(&raw2, HOME_URL).await;
        if cookie_get(&self.session, "abRequestId").unwrap_or_default().is_empty() {
            return Err("初始页面导航未返回 abRequestId（网络受限或被风控拦截）".to_string());
        }
        Ok(())
    }

    async fn fetch_honeypot(&mut self) -> Result<(), String> {
        let api = "/api/p/pj";
        let release = reference_release();
        let ua = release.get("userAgent").and_then(|v| v.as_str()).unwrap_or(state::DEFAULT_USER_AGENT);
        let sec_ch_ua = release.get("secChUa").and_then(|v| v.as_str()).unwrap_or(state::DEFAULT_SEC_CH_UA);
        let headers = vec![
            ("sec-ch-ua-platform".to_string(), "\"Windows\"".to_string()),
            ("referer".to_string(), format!("{WEB_URL}/")),
            ("user-agent".to_string(), ua.to_string()),
            ("accept".to_string(), ACCEPT.to_string()),
            ("sec-ch-ua".to_string(), sec_ch_ua.to_string()),
            ("content-type".to_string(), CONTENT_TYPE.to_string()),
            ("sec-ch-ua-mobile".to_string(), "?0".to_string()),
            ("accept-language".to_string(), ACCEPT_LANGUAGE.to_string()),
            ("origin".to_string(), ORIGIN.to_string()),
            ("priority".to_string(), PRIORITY.to_string()),
            ("sec-fetch-dest".to_string(), "empty".to_string()),
            ("sec-fetch-mode".to_string(), "cors".to_string()),
            ("sec-fetch-site".to_string(), "same-site".to_string()),
        ];
        let url = format!("{AS_URL}{api}");
        let cookie = wire_cookie_for_url(&self.session, &url);
        let wire = build_login_headers(&headers, Some(&cookie), "honeypot")?;
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "POST", &url, &wire, Some("{\"callFrom\":\"xhs-pc-web\"}"), None).await?;
        self.merge_response(&raw, &url).await;
        Ok(())
    }

    async fn fetch_redcaptcha(&mut self) -> Result<(), String> {
        let api = "/api/redcaptcha/v2/getconfig";
        let (headers, body) = self.signed_params(api, "{}", "POST", true, Some("0201"), true, None, Some("security_initial"))?;
        let url = format!("{BASE_URL}{api}");
        let cookie = wire_cookie_for_url(&self.session, &url);
        let wire = build_login_headers(&headers, Some(&cookie), "post")?;
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "POST", &url, &wire, Some(&body), None).await?;
        self.merge_response(&raw, &url).await;
        Ok(())
    }

    async fn fetch_sem_sdk(&mut self) -> Result<(), String> {
        let api = "/data/sem_sdk";
        let (headers, _) = self.signed_params(api, "", "GET", true, Some("0201"), false, None, Some("security_initial"))?;
        let wire = build_login_headers(&headers, None, "sem")?;
        let url = format!("{SEM_URL}{api}");
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "GET", &url, &wire, None, None).await?;
        self.merge_response(&raw, &url).await;
        Ok(())
    }

    async fn post_scripting(&mut self, payload: &str, tier: &str, mns_profile: &str) -> Result<Value, String> {
        let api = "/api/sec/v1/scripting";
        let (headers, body) = self.signed_params(api, payload, "POST", true, Some(tier), false, None, Some(mns_profile))?;
        let url = format!("{AS_URL}{api}");
        let cookie = wire_cookie_for_url(&self.session, &url);
        let wire = build_login_headers(&headers, Some(&cookie), "security")?;
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "POST", &url, &wire, Some(&body), None).await?;
        self.merge_response(&raw, &url).await;
        let res = parse_response_json(&raw, "scripting")?;
        let success = res.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
        if !resp_ok(raw.status) || !success {
            let msg = res.get("msg").and_then(|v| v.as_str()).unwrap_or("").to_string();
            return Err(if msg.is_empty() { format!("scripting HTTP {}", raw.status) } else { msg });
        }
        Ok(res)
    }

    async fn initialize_security(&mut self) -> Result<(), String> {
        if self.session.dsl.is_none() {
            let client = self.session.client.clone();
            let dsl = ds::fetch_dsl_with_client(&client)?;
            self.session.dsl = Some(dsl);
        }
        self.fetch_honeypot().await?;
        self.fetch_redcaptcha().await?;
        self.fetch_sem_sdk().await?;
        let ds_res = self
            .post_scripting(
                "{\"callFrom\":\"web\",\"callback\":\"\",\"type\":\"ds\",\"appId\":\"xhs-pc-web\"}",
                "0201",
                "security_initial",
            )
            .await?;
        let ds_code = ds_res
            .get("data")
            .and_then(|d| d.get("data"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let dsl = ds::extract_dsl(ds_code)
            .ok_or_else(|| "DS 安全脚本响应为空或缺少 getdss() 定义".to_string())?;
        self.session.dsl = Some(dsl);
        self.fetch_sbtsource().await?;
        let sec_res = self
            .post_scripting(
                "{\"callFrom\":\"web\",\"callback\":\"seccallback\"}",
                "0101",
                "security_callback",
            )
            .await?;
        let data = sec_res.get("data").cloned().unwrap_or_else(|| json!({}));
        let sec_poison_id = data.get("secPoisonId").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let scripting_code = data.get("data").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if sec_poison_id.is_empty() || scripting_code.encode_utf16().count() < 1000 {
            return Err("seccallback response is missing secPoisonId or program data".to_string());
        }
        let ua = release_str("userAgent", state::DEFAULT_USER_AGENT);
        let websectiga = generate_websectiga(&scripting_code, &ua, "Win32", HOME_URL)?;
        cookie_set(&mut self.session, "websectiga", &websectiga);
        cookie_set(&mut self.session, "sec_poison_id", &sec_poison_id);
        let tiga_time = now_ms();
        self.session.dsllt = Some(tiga_time);
        self.tiga_updated = true;
        Ok(())
    }

    async fn fetch_sbtsource(&mut self) -> Result<(), String> {
        let api = "/api/sec/v1/sbtsource";
        let payload = "{\"callFrom\":\"web\",\"appId\":\"xhs-pc-web\"}";
        let (headers, body) = self.signed_params(api, payload, "POST", true, Some("0201"), false, None, Some("security_initial"))?;
        let url = format!("{AS_URL}{api}");
        let cookie = wire_cookie_for_url(&self.session, &url);
        let wire = build_login_headers(&headers, Some(&cookie), "security")?;
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "POST", &url, &wire, Some(&body), None).await?;
        self.merge_response(&raw, &url).await;
        Ok(())
    }

    async fn activate(&mut self) -> Result<(), String> {
        let api = "/api/sns/web/v1/login/activate";
        let (private_b64, public_b64) = create_handshake();
        let payload = json!({ "client_public_key_base64": public_b64 });
        let (headers, body) = self.signed_params(api, &json_compact(&payload), "POST", false, Some("0101"), true, None, Some("activate"))?;
        let url = format!("{BASE_URL}{api}");
        let cookie = wire_cookie_for_url(&self.session, &url);
        let wire = build_login_headers(&headers, Some(&cookie), "post")?;
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "POST", &url, &wire, Some(&body), None).await?;
        self.merge_response(&raw, &url).await;
        let res = parse_response_json(&raw, "login/activate")?;
        let success = res.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
        if !resp_ok(raw.status) || !success {
            let msg = res.get("msg").and_then(|v| v.as_str()).unwrap_or("");
            return Err(if msg.is_empty() { format!("login/activate HTTP {}", raw.status) } else { msg.to_string() });
        }
        let data = res.get("data").cloned().unwrap_or_else(|| json!({}));
        let visitor_session = data.get("session").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if !visitor_session.is_empty() {
            cookie_set(&mut self.session, "web_session", &visitor_session);
        }
        if cookie_get(&self.session, "web_session").unwrap_or_default().is_empty() {
            return Err("login/activate 握手未下发访客 web_session".to_string());
        }
        let encrypted_ssk = data.get("ssk").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if encrypted_ssk.is_empty() {
            return Err("login/activate 握手未下发加密 SSK".to_string());
        }
        let ssk = accept_ssk(&private_b64, &encrypted_ssk, SERVER_PUBLIC_KEY)?;
        let web_ssk = format!("{{\"xhs-pc-web\":\"{}\"}}", ssk);
        self.session.web_ssk = Some(web_ssk);
        self.session.fingerprint_ready = true;
        Ok(())
    }

    async fn fetch_gid(&mut self) -> Result<Option<String>, String> {
        if self.webprofile_reported {
            if let Some(gid) = cookie_get(&self.session, "gid") {
                if !gid.is_empty() {
                    return Ok(Some(gid));
                }
            }
        }
        let api = "/api/sec/v1/shield/webprofile";
        let profile_data = if let Some(pd) = &self.profile_data {
            pd.clone()
        } else {
            let opts = profile_data_options(&self.session);
            let pd = generate_profile_data(&opts)?;
            self.profile_data = Some(pd.clone());
            pd
        };
        let sdk_version = release_str("webProfileSdkVersion", "4.4.3");
        let data = json!({
            "platform": "Windows",
            "sdkVersion": sdk_version,
            "svn": "2",
            "profileData": profile_data,
        });
        let body_json = json_compact(&data);
        let (headers, body) = self.signed_params(api, &body_json, "POST", true, Some("0301"), false, Some(true), Some("webprofile"))?;
        let url = format!("{AS_URL}{api}");
        let cookie = wire_cookie_for_url(&self.session, &url);
        let wire = build_login_headers(&headers, Some(&cookie), "security")?;
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "POST", &url, &wire, Some(&body), None).await?;
        self.merge_response(&raw, &url).await;
        let res = parse_response_json(&raw, "webprofile")?;
        let success_true = res.get("success").and_then(|v| v.as_bool()) == Some(true);
        let code_zero = res.get("code").and_then(|v| v.as_i64()) == Some(0);
        if resp_ok(raw.status) && (success_true || code_zero) {
            let gid = cookie_get(&self.session, "gid").unwrap_or_default();
            if gid.is_empty() {
                return Ok(None);
            }
            self.webprofile_reported = true;
            self.session.fingerprint_ready = true;
            return Ok(Some(gid));
        }
        Ok(None)
    }

    async fn ensure_webprofile(&mut self) -> Result<String, String> {
        let gid = self
            .fetch_gid()
            .await?
            .ok_or_else(|| "webprofile 请求完成但未下发 gid".to_string())?;
        cookie_set(&mut self.session, "gid", &gid);
        Ok(gid)
    }

    async fn send_phone_code(&mut self, phone: &str, zone: &str) -> Result<Value, String> {
        let api = "/api/sns/web/v2/login/send_code";
        let query = urlencode_params(&[("phone", phone), ("zone", zone), ("type", "login")]);
        let splice_api = format!("{api}?{query}");
        let (headers, _) = self.signed_params(&splice_api, "", "GET", false, None, true, None, None)?;
        let url = format!("{BASE_URL}{splice_api}");
        let cookie = wire_cookie_for_url(&self.session, &url);
        let wire = build_login_headers(&headers, Some(&cookie), "get")?;
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "GET", &url, &wire, None, None).await?;
        self.merge_response(&raw, &url).await;
        parse_response_json(&raw, "send_code")
    }

    async fn check_code(&mut self, phone: &str, code: &str, zone: &str) -> Result<Value, String> {
        let api = "/api/sns/web/v1/login/check_code";
        let query = urlencode_params(&[("phone", phone), ("zone", zone), ("code", code)]);
        let splice_api = format!("{api}?{query}");
        let (headers, _) = self.signed_params(&splice_api, "", "GET", false, None, true, None, None)?;
        let url = format!("{BASE_URL}{splice_api}");
        let cookie = wire_cookie_for_url(&self.session, &url);
        let wire = build_login_headers(&headers, Some(&cookie), "get")?;
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "GET", &url, &wire, None, None).await?;
        self.merge_response(&raw, &url).await;
        parse_response_json(&raw, "check_code")
    }

    async fn login_by_code(&mut self, phone: &str, zone: &str, mobile_token: &str) -> Result<Value, String> {
        let api = "/api/sns/web/v2/login/code";
        let payload = json!({
            "mobile_token": mobile_token,
            "zone": zone,
            "phone": phone,
        });
        let body_json = json_compact(&payload);
        let (headers, body) = self.signed_params(api, &body_json, "POST", false, None, true, None, None)?;
        let url = format!("{BASE_URL}{api}");
        let cookie = wire_cookie_for_url(&self.session, &url);
        let wire = build_login_headers(&headers, Some(&cookie), "post")?;
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "POST", &url, &wire, Some(&body), None).await?;
        self.merge_response(&raw, &url).await;
        parse_response_json(&raw, "login/code")
    }

    async fn get_user_info(&mut self) -> Result<(bool, Value), String> {
        let api = "/api/sns/web/v2/user/me";
        let (headers, _) = self.signed_params(api, "", "GET", false, None, true, None, None)?;
        let url = format!("{BASE_URL}{api}");
        let cookie = wire_cookie_for_url(&self.session, &url);
        let wire = build_login_headers(&headers, Some(&cookie), "get")?;
        let client = self.session.client.clone();
        let raw = http::send_request(&client, "GET", &url, &wire, None, None).await?;
        self.merge_response(&raw, &url).await;
        let res = parse_response_json(&raw, "user/me")?;
        let ok = res.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
        let info = res.get("data").cloned().unwrap_or_else(|| json!({}));
        Ok((ok, info))
    }
}

fn cookie_pairs_from_session(session: &Session) -> Vec<(String, String)> {
    session
        .cookies
        .iter()
        .map(|c| (c.name.clone(), c.value.clone()))
        .collect()
}

fn clear_pending(paths: &Paths) {
    let path = pending_path(paths);
    let _ = std::fs::remove_file(path);
}

/// 发送手机验证码：初始化匿名会话 → security → activate → webprofile → send_code → 写 pending。
pub async fn login_send(env: Option<&str>, phone: &str) -> Result<Value, String> {
    let paths = resolve_paths(env);
    let now = now_ms();
    let mut ctx = LoginCtx::new(new_login_session(env, Vec::new(), now, "", false)?);
    ctx.initialize_navigation().await?;
    let ab_request_id = cookie_get(&ctx.session, "abRequestId").unwrap_or_default();
    let ts = now_ms();
    let mut rng = rand::rng();
    let a1 = generate_a1(ts, &mut rng);
    let wid = web_id(&a1);
    let loadts = ts + rand::random_range(50..=200u64);
    let ets = normalize_ets_timestamp(ts);
    let web_build = release_str("webBuild", state::DEFAULT_WEB_BUILD);
    let app_id = release_str("appId", "xhs-pc-web");
    let initial = vec![
        CookiePair { name: "abRequestId".to_string(), value: ab_request_id },
        CookiePair { name: "ets".to_string(), value: ets.to_string() },
        CookiePair { name: "webBuild".to_string(), value: web_build.clone() },
        CookiePair { name: "xsecappid".to_string(), value: app_id },
        CookiePair { name: "loadts".to_string(), value: loadts.to_string() },
        CookiePair { name: "a1".to_string(), value: a1 },
        CookiePair { name: "webId".to_string(), value: wid },
    ];
    let fresh = new_login_session(env, initial, loadts, &web_build, false)?;
    ctx = LoginCtx::new(fresh);
    ctx.initialize_security().await?;
    ctx.activate().await?;
    ctx.ensure_webprofile().await?;
    let res = ctx.send_phone_code(phone, "86").await?;
    let success = res.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
    if !success {
        let msg = res.get("msg").and_then(|v| v.as_str()).unwrap_or("");
        return Ok(json!({
            "ok": false,
            "msg": format!("发送验证码失败: {}", truncate_chars(msg, 200)),
        }));
    }
    let cookies: IndexMap<String, String> = ctx
        .session
        .cookies
        .iter()
        .map(|c| (c.name.clone(), c.value.clone()))
        .collect();
    let pending = PendingLogin {
        phone: phone.to_string(),
        cookies,
    };
    write_pending(&pending_path(&paths), &pending)?;
    Ok(json!({ "ok": true, "msg": "验证码已发送" }))
}

fn json_str_or_empty(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn json_msg_or(v: &Value, default: &str) -> String {
    match v.get("msg") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => default.to_string(),
        Some(other) => other.to_string(),
    }
}

/// 校验验证码并写回 cookies.json。
pub async fn login_verify(env: Option<&str>, phone: &str, code: &str) -> Result<Value, String> {
    let paths = resolve_paths(env);
    let pending = match read_pending(&pending_path(&paths))? {
        Some(p) => p,
        None => {
            return Ok(json!({ "ok": false, "msg": "没有待验证的登录会话，先跑 send" }));
        }
    };
    let cookies_vec: Vec<CookiePair> = pending
        .cookies
        .iter()
        .map(|(k, v)| CookiePair { name: k.clone(), value: v.clone() })
        .collect();
    let loadts = cookie_get_from(&cookies_vec, "loadts")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or_else(now_ms);
    let web_build = cookie_get_from(&cookies_vec, "webBuild")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| state::DEFAULT_WEB_BUILD.to_string());
    let fingerprint_ready = cookie_get_from(&cookies_vec, "gid")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    let session = new_login_session(env, cookies_vec, loadts, &web_build, fingerprint_ready)?;
    let mut ctx = LoginCtx::new(session);
    let zone = "86";
    let check_res = match ctx.check_code(phone, code, zone).await {
        Ok(v) => v,
        Err(e) => {
            clear_pending(&paths);
            return Err(e);
        }
    };
    let check_success = check_res.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
    if !check_success {
        clear_pending(&paths);
        let msg = json_msg_or(&check_res, "验证码验证失败");
        return Ok(json!({ "ok": false, "msg": format!("验证失败: {}", truncate_chars(&msg, 200)) }));
    }
    let mobile_token = check_res
        .get("data")
        .and_then(|d| d.get("mobile_token"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if mobile_token.is_empty() {
        clear_pending(&paths);
        let msg = json_msg_or(&check_res, "验证码响应缺少 mobile_token");
        return Ok(json!({ "ok": false, "msg": format!("验证失败: {}", truncate_chars(&msg, 200)) }));
    }
    let login_res = match ctx.login_by_code(phone, zone, mobile_token).await {
        Ok(v) => v,
        Err(e) => {
            clear_pending(&paths);
            return Err(e);
        }
    };
    let login_success = login_res.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
    if !login_success {
        clear_pending(&paths);
        let msg = json_msg_or(&login_res, "登录失败");
        return Ok(json!({ "ok": false, "msg": format!("验证失败: {}", truncate_chars(&msg, 200)) }));
    }
    let new_session = login_res
        .get("data")
        .and_then(|d| d.get("session"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if new_session.is_empty() {
        clear_pending(&paths);
        let msg = json_msg_or(&login_res, "登录响应缺少 session");
        return Ok(json!({ "ok": false, "msg": format!("验证失败: {}", truncate_chars(&msg, 200)) }));
    }
    cookie_remove(&mut ctx.session, "web_session");
    cookie_set(&mut ctx.session, "web_session", &new_session);
    let (user_ok, info) = match ctx.get_user_info().await {
        Ok(v) => v,
        Err(e) => {
            clear_pending(&paths);
            return Err(e);
        }
    };
    let guest_check = json!({ "data": info.clone() });
    if !user_ok || !map_user_me_guest(&guest_check) {
        clear_pending(&paths);
        return Ok(json!({ "ok": false, "msg": "正式会话验证失败，拒绝写入访客 cookie" }));
    }
    let pairs = cookie_pairs_from_session(&ctx.session);
    let text = serialize_cookies_json(&pairs)?;
    if let Some(parent) = paths.cookie.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建 cookies 目录失败: {e}"))?;
    }
    std::fs::write(&paths.cookie, text).map_err(|e| format!("写入 cookies.json 失败: {e}"))?;
    clear_pending(&paths);
    let nickname = json_str_or_empty(info.get("nickname"));
    let red_id = json_str_or_empty(info.get("red_id"));
    let cookie_count = pairs.iter().filter(|(name, _)| !name.is_empty()).count();
    Ok(json!({
        "ok": true,
        "msg": "登录成功",
        "user": nickname,
        "red_id": red_id,
        "cookie_count": cookie_count,
    }))
}

fn cookie_get_from(cookies: &[CookiePair], name: &str) -> Option<String> {
    cookies.iter().find(|c| c.name == name).map(|c| c.value.clone())
}

/// 供 CLI 使用：verify 异常时清理 pending 文件。
pub fn clear_pending_state(env: Option<&str>) {
    let paths = resolve_paths(env);
    clear_pending(&paths);
}

/// 在当前用户已登录会话（读取 cookies.json 的 a1/web_session 等）基础上重跑安全引导（websectiga → webprofile），
/// 保留原登录身份，不把 web_session 覆盖成访客态；不写坏原 cookies 文件。
pub async fn refresh_security_session(env: Option<&str>) -> Result<Session, String> {
    let base = crate::session::build_session(env)?;
    const PRESERVE: [&str; 6] = ["web_session", "id_token", "customer-sso-sid", "access-token-creator.xiaohongshu.com", "galaxy_creator_session_id", "secure_session"];
    let saved: Vec<(String, String)> = PRESERVE.iter()
        .filter_map(|name| base.cookies.iter().find(|c| c.name == *name).map(|c| (c.name.clone(), c.value.clone())))
        .collect();
    let mut ctx = LoginCtx::new(base);
    ctx.initialize_navigation().await.map_err(|e| format!("初始导航失败：{e}"))?;
    ctx.initialize_security().await.map_err(|e| format!("websectiga 安全初始化失败：{e}"))?;
    ctx.activate().await.map_err(|e| format!("activate 握手失败：{e}"))?;
    for (k, v) in &saved {
        cookie_set(&mut ctx.session, k, v);
    }
    ctx.ensure_webprofile().await.map_err(|e| format!("webprofile/gid 拉取失败：{e}"))?;
    Ok(ctx.session)
}
