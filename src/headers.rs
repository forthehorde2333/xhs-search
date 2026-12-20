//! 业务头顺序模板与签名请求组装。

use md5::{Digest, Md5};

use crate::config::cookie_header;
use crate::ds;
use crate::session::Session;
use crate::sign::mns::{PackInput, sign_mns0301};
use crate::sign::rap::{RapRng, build_rap};
use crate::sign::xs::{XsOptions, encode_xs, x4_label};
use crate::sign::xs_common::{XsCommonOptions, xs_common};
use crate::signcfg::RAP_FINGERPRINT_TEMPLATE_JSON;
use crate::state::{self, now_ms};

pub use crate::state::{DEFAULT_SEC_CH_UA, DEFAULT_USER_AGENT};

const ACCEPT: &str = "application/json, text/plain, */*";
const ACCEPT_LANGUAGE: &str = "zh-CN,zh;q=0.9,en;q=0.8,zh-TW;q=0.7,ja;q=0.6";
const ACCEPT_ENCODING: &str = "gzip, deflate, br, zstd";
const ORIGIN: &str = "https://www.xiaohongshu.com";
const REFERER: &str = "https://www.xiaohongshu.com/";
const PRIORITY: &str = "u=1, i";
const SEC_FETCH_DEST: &str = "empty";
const SEC_FETCH_MODE: &str = "cors";
const SEC_FETCH_SITE: &str = "same-site";
const CONTENT_TYPE: &str = "application/json;charset=UTF-8";

const POST_ORDER: [&str; 17] = [
    "referer", "x-xray-traceid", "x-t", "x-b3-traceid", "x-s-common",
    "user-agent", "accept", "content-type", "x-s", "accept-encoding",
    "accept-language", "cookie", "origin", "priority", "sec-fetch-dest",
    "sec-fetch-mode", "sec-fetch-site",
];
const GET_ORDER: [&str; 16] = [
    "referer", "x-xray-traceid", "x-t", "x-b3-traceid", "x-s-common",
    "user-agent", "accept", "x-s", "accept-encoding", "accept-language",
    "cookie", "origin", "priority", "sec-fetch-dest", "sec-fetch-mode",
    "sec-fetch-site",
];
const RAP_POST_ORDER: [&str; 18] = [
    "referer", "x-xray-traceid", "x-t", "x-b3-traceid", "x-s-common",
    "x-rap-param", "accept", "content-type", "x-s", "user-agent",
    "accept-encoding", "accept-language", "cookie", "origin", "priority",
    "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site",
];
const RAP_GET_ORDER: [&str; 17] = [
    "referer", "x-xray-traceid", "x-t", "x-b3-traceid", "x-s-common",
    "x-rap-param", "user-agent", "accept", "x-s", "accept-encoding",
    "accept-language", "cookie", "origin", "priority", "sec-fetch-dest",
    "sec-fetch-mode", "sec-fetch-site",
];
const XY_RAP_POST_ORDER: [&str; 19] = [
    "xy-direction", "referer", "x-xray-traceid", "x-t", "x-b3-traceid",
    "x-s-common", "x-rap-param", "accept", "content-type", "x-s",
    "user-agent", "accept-encoding", "accept-language", "cookie", "origin",
    "priority", "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site",
];
const XY_RAP_GET_ORDER: [&str; 18] = [
    "xy-direction", "referer", "x-xray-traceid", "x-t", "x-b3-traceid",
    "x-s-common", "x-rap-param", "user-agent", "accept", "x-s",
    "accept-encoding", "accept-language", "cookie", "origin", "priority",
    "sec-fetch-dest", "sec-fetch-mode", "sec-fetch-site",
];

/// 测试或特殊链路可注入的签名材料；为 None 时按真实算法生成。
#[derive(Debug, Clone, Default)]
pub struct SignOverrides {
    pub xt: Option<String>,
    pub xs: Option<String>,
    pub xs_common: Option<String>,
    pub x_rap: Option<String>,
    pub xy: Option<String>,
    pub b3trace: Option<String>,
    pub xray: Option<String>,
}

/// 搜索接口走 so 域名，其余走 edith 域名。
pub fn base_origin(api: &str) -> &'static str {
    let path = api.split('?').next().unwrap_or(api).trim_end_matches('/');
    if path == "/api/sns/web/v2/search/notes" || path == "/api/sns/web/v1/search/notes" {
        "https://so.xiaohongshu.com"
    } else {
        "https://edith.xiaohongshu.com"
    }
}

fn marker_path(api: &str) -> &str {
    api.split('?').next().unwrap_or(api).trim_matches('/')
}

const RAP_PATH_MARKERS: [&str; 6] = [
    "api/sns/web/v1/homefeed",
    "api/sns/web/v1/search/notes",
    "api/sns/web/v2/search/notes",
    "api/sns/web/v1/user_posted",
    "api/sns/web/v1/feed",
    "api/sns/web/v1/comment/post",
];
const XY_PATH_MARKERS: [&str; 2] = ["api/sns/web/v1/homefeed", "api/sns/web/v1/feed"];

/// 是否需要 x-rap-param（浏览器实抓白名单）。
pub fn needs_rap(api: &str) -> bool {
    let path = marker_path(api);
    for m in RAP_PATH_MARKERS {
        if m.contains("user_posted") {
            if path.contains(m) {
                return true;
            }
        } else if path == m {
            return true;
        }
    }
    false
}

/// 是否需要 xy-direction（仅 homefeed / feed）。
pub fn needs_xy(api: &str) -> bool {
    let path = marker_path(api);
    XY_PATH_MARKERS.contains(&path)
}

/// PC 端 xy-direction = murmur3_32(user_id, 151488) % 100 + 1；空 user_id 返回 0。
pub fn xy_direction(user_id: &str) -> u32 {
    state::xy_direction(user_id)
}

/// 取 api 对应的 host（用于 host-only cookie 选择）。
pub fn host_of(api: &str) -> String {
    if api.starts_with("http://") || api.starts_with("https://") {
        return host_of_url(api);
    }
    let origin = base_origin(api);
    origin.split("://").nth(1).unwrap_or("").to_string()
}

/// 从完整 URL 取 host。
pub fn host_of_url(url: &str) -> String {
    url.split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or("")
        .to_string()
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

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    rand::fill(&mut buf);
    buf
}

fn random_hex(len: usize) -> String {
    let mut out = String::with_capacity(len);
    while out.len() < len {
        let mut buf = [0u8; 8];
        rand::fill(&mut buf);
        for b in buf {
            out.push_str(&format!("{b:02x}"));
            if out.len() >= len {
                break;
            }
        }
    }
    out.truncate(len);
    out
}

fn random_u64() -> u64 {
    u64::from_le_bytes(random_bytes::<8>())
}

fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    let bytes = s.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err("hex 长度为奇数".to_string());
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for i in (0..bytes.len()).step_by(2) {
        let hi = (bytes[i] as char)
            .to_digit(16)
            .ok_or_else(|| "非法 hex".to_string())?;
        let lo = (bytes[i + 1] as char)
            .to_digit(16)
            .ok_or_else(|| "非法 hex".to_string())?;
        out.push(((hi << 4) | lo) as u8);
    }
    Ok(out)
}

fn rap_fingerprint() -> Result<&'static [u8], String> {
    static FP: std::sync::OnceLock<Result<Vec<u8>, String>> = std::sync::OnceLock::new();
    let cached = FP.get_or_init(|| {
        let v: serde_json::Value = serde_json::from_str(RAP_FINGERPRINT_TEMPLATE_JSON)
            .map_err(|e| format!("rap_fingerprint_template.json 解析失败: {e}"))?;
        let hex = v
            .get("bodyUnmaskedHex")
            .and_then(|x| x.as_str())
            .ok_or_else(|| "rap_fingerprint_template.json 缺少 bodyUnmaskedHex".to_string())?;
        decode_hex(hex)
    });
    cached.as_deref().map_err(|e| e.clone())
}

fn a1_of(session: &Session) -> Result<String, String> {
    session
        .cookies
        .iter()
        .find(|c| c.name == "a1")
        .map(|c| c.value.clone())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "cookies 里缺 a1".to_string())
}

fn compute_xs(
    api: &str,
    data: &str,
    a1: &str,
    ts: u64,
    session: &Session,
) -> Result<String, String> {
    let tier = state::resolve_mns_tier(api, session.fingerprint_ready);
    if tier != "0301" {
        return Err(format!("首版只支持 mns0301（当前档位 {tier}）"));
    }
    let material = state::mns_stage_material("0301")?;
    let version = u32::from_le_bytes(random_bytes::<4>());
    let p = PackInput {
        api: api.to_string(),
        data: data.to_string(),
        full_len: 0,
        a1: a1.to_string(),
        app_id: session.app_id.clone(),
        device_tag: "a3".to_string(),
        version,
        ts,
        loadts: session.loadts,
        seq: session.seq,
        env_const: material.env_const,
        env_fp_tail: material.env_fp_tail,
    };
    let x3 = sign_mns0301(&p)?;
    let x4 = x4_label(data);
    let opts = XsOptions {
        sign_version: Some(session.sign_version.clone()),
        app_id: Some(session.app_id.clone()),
        platform: Some(session.platform.clone()),
        x5: Some(md5_hex_of(&format!("{api}{data}"))),
        x6: None,
        x7: None,
    };
    Ok(encode_xs(&x3, x4, &opts))
}

/// 组装签名请求头与 body。返回 (有序头列表, body)。
pub fn signed_request_params(
    session: &mut Session,
    api: &str,
    data: &str,
    method: &str,
    overrides: &SignOverrides,
) -> Result<(Vec<(String, String)>, String), String> {
    let is_get = method.eq_ignore_ascii_case("GET");
    let has_rap = needs_rap(api);
    let has_xy = needs_xy(api);

    let a1 = a1_of(session)?;
    session.seq = session.seq.wrapping_add(1);
    let now = now_ms();
    let xt = overrides.xt.clone().unwrap_or_else(|| now.to_string());
    let ts = xt.parse::<u64>().unwrap_or(now);
    let b3 = overrides
        .b3trace
        .clone()
        .unwrap_or_else(|| random_hex(16));
    let xray = overrides.xray.clone().unwrap_or_else(|| {
        let seq = session.seq as u64;
        let part1 = (now.wrapping_shl(23) | (seq & 0x7f_ffff)) & 0xffff_ffff_ffff_ffff;
        format!("{part1:016x}{:016x}", random_u64())
    });
    let x_s = match &overrides.xs {
        Some(v) => v.clone(),
        None => compute_xs(api, data, &a1, ts, session)?,
    };
    let x_s_common = match &overrides.xs_common {
        Some(v) => v.clone(),
        None => {
            let b1 = state::generate_b1_at(&mut session.b1_state, ts);
            let dsl_pair = ds::ds_pair(session)?;
            let opts = XsCommonOptions {
                b1b1: None,
                sign_version: Some(session.sign_version.clone()),
                platform: Some(session.platform.clone()),
                app_id: Some(session.app_id.clone()),
                web_build: Some(session.web_build.clone()),
                sign_count: Some(session.sign_count),
            };
            xs_common(&a1, &xt, &x_s, &dsl_pair, &b1, &opts)
        }
    };
    let x_rap = if has_rap {
        Some(match &overrides.x_rap {
            Some(v) => v.clone(),
            None => {
                let fp = rap_fingerprint()?;
                let mut rng = RapRng::new();
                build_rap(api, data, fp, &mut rng)
            }
        })
    } else {
        None
    };
    let xy = if has_xy {
        Some(match &overrides.xy {
            Some(v) => v.clone(),
            None => match &session.user_id {
                Some(uid) if !uid.is_empty() => state::xy_direction(uid).to_string(),
                _ => return Err("该接口需要 xy-direction，user_id 缺失".to_string()),
            },
        })
    } else {
        None
    };
    let host = host_of(api);
    let cookie = cookie_header(&session.host_cookie_list(&host, &session.cookie_map()));
    let user_agent = session.user_agent.clone();

    let order: &[&str] = if has_xy {
        if is_get {
            &XY_RAP_GET_ORDER
        } else {
            &XY_RAP_POST_ORDER
        }
    } else if has_rap {
        if is_get {
            &RAP_GET_ORDER
        } else {
            &RAP_POST_ORDER
        }
    } else if is_get {
        &GET_ORDER
    } else {
        &POST_ORDER
    };

    let mut headers = Vec::with_capacity(order.len());
    for name in order {
        let value = match *name {
            "xy-direction" => xy.clone(),
            "referer" => Some(REFERER.to_string()),
            "x-xray-traceid" => Some(xray.clone()),
            "x-t" => Some(xt.clone()),
            "x-b3-traceid" => Some(b3.clone()),
            "x-s-common" => Some(x_s_common.clone()),
            "x-rap-param" => x_rap.clone(),
            "user-agent" => Some(user_agent.clone()),
            "accept" => Some(ACCEPT.to_string()),
            "content-type" => Some(CONTENT_TYPE.to_string()),
            "x-s" => Some(x_s.clone()),
            "accept-encoding" => Some(ACCEPT_ENCODING.to_string()),
            "accept-language" => Some(ACCEPT_LANGUAGE.to_string()),
            "cookie" => Some(cookie.clone()),
            "origin" => Some(ORIGIN.to_string()),
            "priority" => Some(PRIORITY.to_string()),
            "sec-fetch-dest" => Some(SEC_FETCH_DEST.to_string()),
            "sec-fetch-mode" => Some(SEC_FETCH_MODE.to_string()),
            "sec-fetch-site" => Some(SEC_FETCH_SITE.to_string()),
            _ => None,
        };
        if let Some(v) = value {
            headers.push(((*name).to_string(), v));
        }
    }
    let body = if is_get { String::new() } else { data.to_string() };
    Ok((headers, body))
}
