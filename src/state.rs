//! PC 设备状态推导：webBuild → release（UA/signVersion/sec-ch-ua）、MNS 档位与
//! env 材料、dsl_pair 拼接、b1 生成时刻、xy-direction（murmur3_32）。

use crate::sign::b1::{B1Options, generate_b1};
use crate::signcfg::REFERENCE_PROFILE_JSON;

/// 当前时间（Unix 毫秒）。
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 默认 UA（Chrome 152，对应 webBuild 6.47.2）。
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/152.0.0.0 Safari/537.36";
/// 默认 sec-ch-ua（Chrome 152）。
pub const DEFAULT_SEC_CH_UA: &str =
    "\"Not;A=Brand\";v=\"8\", \"Chromium\";v=\"152\", \"Google Chrome\";v=\"152\"";
/// 默认 webBuild。
pub const DEFAULT_WEB_BUILD: &str = "6.47.2";

/// 一次 release 对应的浏览器标识与签名版本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub web_build: String,
    pub sign_version: String,
    pub user_agent: String,
    pub sec_ch_ua: String,
    pub platform: String,
    pub app_id: String,
}

/// 按 cookie 中的 webBuild 推导 release（对齐 Python 的 webBuild 切换逻辑）。
pub fn release_for_web_build(web_build: &str) -> Release {
    let web_build = if web_build.is_empty() {
        DEFAULT_WEB_BUILD.to_string()
    } else {
        web_build.to_string()
    };
    let (sign_version, user_agent, sec_ch_ua) = match web_build.as_str() {
        "6.32.2" => (
            "4.3.7".to_string(),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36".to_string(),
            "\"Not;A=Brand\";v=\"8\", \"Chromium\";v=\"150\", \"Google Chrome\";v=\"150\"".to_string(),
        ),
        _ => (
            "4.4.3".to_string(),
            DEFAULT_USER_AGENT.to_string(),
            DEFAULT_SEC_CH_UA.to_string(),
        ),
    };
    Release {
        web_build,
        sign_version,
        user_agent,
        sec_ch_ua,
        platform: "Windows".to_string(),
        app_id: "xhs-pc-web".to_string(),
    }
}

/// MNS 档位环境材料（envConst + 14 字节 envFpTail）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MnsStageMaterial {
    pub tier: String,
    pub env_const: u32,
    pub env_fp_tail: [u8; 14],
}

fn parse_hex_14(s: &str) -> Result<[u8; 14], String> {
    let bytes = s.as_bytes();
    if bytes.len() != 28 {
        return Err(format!("envFpTailHex 必须为 14 bytes，当前 {}", bytes.len() / 2));
    }
    let mut out = [0u8; 14];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = (bytes[i * 2] as char).to_digit(16);
        let lo = (bytes[i * 2 + 1] as char).to_digit(16);
        match (hi, lo) {
            (Some(h), Some(l)) => *slot = ((h << 4) | l) as u8,
            _ => return Err("envFpTailHex 不是合法 hex".to_string()),
        }
    }
    Ok(out)
}

fn stage_name_for_tier(tier: &str) -> Option<&'static str> {
    match tier {
        "0201" => Some("security"),
        "0101" => Some("coldContent"),
        "0301" => Some("steadyContent"),
        _ => None,
    }
}

/// 读取 reference_profile.json 的 mnsStages 中指定档位材料。
pub fn mns_stage_material(tier: &str) -> Result<MnsStageMaterial, String> {
    let name = stage_name_for_tier(tier)
        .ok_or_else(|| format!("unsupported mns tier: {tier}"))?;
    let profile: serde_json::Value =
        serde_json::from_str(REFERENCE_PROFILE_JSON).map_err(|e| format!("reference_profile.json 解析失败: {e}"))?;
    let stage = profile
        .get("mnsStages")
        .and_then(|v| v.get(name))
        .ok_or_else(|| format!("reference_profile.json 缺少 mnsStages.{name}"))?;
    let env_const = stage
        .get("envConst")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| format!("mnsStages.{name}.envConst 缺失"))? as u32;
    let tail_hex = stage
        .get("envFpTailHex")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("mnsStages.{name}.envFpTailHex 缺失"))?;
    let env_fp_tail = parse_hex_14(tail_hex)?;
    Ok(MnsStageMaterial {
        tier: tier.to_string(),
        env_const,
        env_fp_tail,
    })
}

/// 按 loginMnsProfiles[name] 读取 M4 登录链路档位材料。
pub fn login_mns_profile(name: &str) -> Result<MnsStageMaterial, String> {
    let profile: serde_json::Value =
        serde_json::from_str(REFERENCE_PROFILE_JSON).map_err(|e| format!("reference_profile.json 解析失败: {e}"))?;
    let stage = profile
        .get("loginMnsProfiles")
        .and_then(|v| v.get(name))
        .ok_or_else(|| format!("unknown PC MNS profile {name:?}"))?;
    let tier = stage
        .get("tier")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("loginMnsProfiles.{name}.tier 缺失"))?;
    let env_const = stage
        .get("envConst")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| format!("loginMnsProfiles.{name}.envConst 缺失"))? as u32;
    let tail_hex = stage
        .get("envFpTailHex")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("loginMnsProfiles.{name}.envFpTailHex 缺失"))?;
    Ok(MnsStageMaterial {
        tier: tier.to_string(),
        env_const,
        env_fp_tail: parse_hex_14(tail_hex)?,
    })
}

/// 按接口解析 mns 档位（对齐 Python resolve_mns_tier）。
/// 首版签名只实现 0301；未就绪档位留 M4。
pub fn resolve_mns_tier(api: &str, fingerprint_ready: bool) -> &'static str {
    if fingerprint_ready {
        return "0301";
    }
    if api.contains("/api/sec/v1/") || api.contains("/api/redcaptcha/") || api.contains("sem_sdk") {
        "0201"
    } else {
        "0101"
    }
}

/// dsl_pair：{dsllt};{dsl}，dsllt 不存在时为字符串 null。
pub fn dsl_pair(dsllt: Option<u64>, dsl: &str) -> Result<String, String> {
    if dsl.is_empty() {
        return Err("_dsl 为空".to_string());
    }
    let left = match dsllt {
        Some(v) => v.to_string(),
        None => "null".to_string(),
    };
    Ok(format!("{left};{dsl}"))
}

/// 按签名时刻生成 b1（调用方先设置 now，避免沿用 loadts）。
pub fn generate_b1_at(b1_state: &mut B1Options, now: u64) -> String {
    b1_state.now = now;
    generate_b1(b1_state)
}

/// 对齐小红书 index.bundle 的 murmurHash3_32。
pub fn murmur3_32(key: &str, seed: u32) -> u32 {
    let data = key.as_bytes();
    let length = data.len();
    let mut h = seed;
    let nblocks = length / 4;
    for i in 0..nblocks {
        let mut k = (data[4 * i] as u32)
            | ((data[4 * i + 1] as u32) << 8)
            | ((data[4 * i + 2] as u32) << 16)
            | ((data[4 * i + 3] as u32) << 24);
        k = k.wrapping_mul(0xcc9e_2d51);
        k = k.rotate_left(15);
        k = k.wrapping_mul(0x1b87_3593);
        h ^= k;
        h = h.rotate_left(13);
        h = h.wrapping_mul(5).wrapping_add(0xe654_6b64);
    }
    let tail_index = 4 * nblocks;
    let mut k = 0u32;
    let rem = length % 4;
    if rem == 3 {
        k ^= (data[tail_index + 2] as u32) << 16;
    }
    if rem >= 2 {
        k ^= (data[tail_index + 1] as u32) << 8;
    }
    if rem >= 1 {
        k ^= data[tail_index] as u32;
        k = k.wrapping_mul(0xcc9e_2d51);
        k = k.rotate_left(15);
        k = k.wrapping_mul(0x1b87_3593);
        h ^= k;
    }
    h ^= length as u32;
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h
}

/// PC 端 xy-direction = murmur3_32(user_id, 151488) % 100 + 1；空 user_id 返回 0。
pub fn xy_direction(user_id: &str) -> u32 {
    if user_id.is_empty() {
        return 0;
    }
    murmur3_32(user_id, 151488) % 100 + 1
}
