//! webprofile `profileData`：字段组装 + UTF-8/Base64 + DES-ECB ZeroPadding + hex。
//!
//! 对齐参考实现 `profile.js`，字段顺序与 `assets/reference_profile.json` 的
//! `webProfile.fields` 完全一致。

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use indexmap::IndexMap;
use serde_json::Value;

use crate::crypto::des::{encrypt_ecb_zero_padding, to_hex_lower};
use crate::session::Session;
use crate::signcfg::REFERENCE_PROFILE_JSON;
use crate::state::now_ms;

/// profileData 的 DES 密钥（UTF-8 8 字节）。
pub const DES_KEY: &[u8; 8] = b"zbp30y86";
/// 模板缺省动态索引（i12）。
pub const DEFAULT_I12_DYNAMIC_INDEXES: [u8; 6] = [18, 53, 69, 86, 103, 120];
/// 旧版 fixture 选择条件：documentCookie 含 `webBuild=6.32.2`。
const WEB_BUILD_632_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36";

/// `generate_profile_data` 的显式输入。
#[derive(Debug, Clone)]
pub struct ProfileOptions {
    pub fields: IndexMap<String, Value>,
    pub timestamp_ms: u64,
    pub ets: u64,
    pub document_cookie: Option<String>,
    pub time_origin: f64,
    pub i12_seed: Option<u8>,
    pub telemetry_fi: Option<u32>,
}

impl Default for ProfileOptions {
    fn default() -> Self {
        let timestamp_ms = now_ms();
        ProfileOptions {
            fields: IndexMap::new(),
            timestamp_ms,
            ets: normalize_ets_timestamp(timestamp_ms),
            document_cookie: None,
            time_origin: 0.0,
            i12_seed: None,
            telemetry_fi: None,
        }
    }
}

fn reference_profile() -> &'static Value {
    static REFERENCE: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    REFERENCE.get_or_init(|| {
        serde_json::from_str(REFERENCE_PROFILE_JSON).expect("invalid reference_profile.json")
    })
}

/// 与 Python `normalize_ets_timestamp` 一致：末位为 1 时加 1。
pub fn normalize_ets_timestamp(timestamp_ms: u64) -> u64 {
    if timestamp_ms % 10 == 1 {
        timestamp_ms + 1
    } else {
        timestamp_ms
    }
}

fn js_number(x: f64) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    x.to_string()
}

fn build_i12_data(seed: u64, template_value: &str, dynamic_indexes: &[u8]) -> Result<String, String> {
    let decoded_bytes = B64
        .decode(template_value)
        .map_err(|e| format!("x83 base64 decode failed: {e}"))?;
    let decoded_text = String::from_utf8(decoded_bytes)
        .map_err(|e| format!("x83 utf8 decode failed: {e}"))?;
    let mut decoded: Value = serde_json::from_str(&decoded_text)
        .map_err(|e| format!("x83 json parse failed: {e}"))?;
    let d = decoded
        .get_mut("d")
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| "x83 json missing d object".to_string())?;
    for index in dynamic_indexes {
        d.insert(index.to_string(), Value::from(seed));
    }
    let serialized = serde_json::to_string(&decoded)
        .map_err(|e| format!("x83 json serialize failed: {e}"))?;
    Ok(B64.encode(serialized.as_bytes()))
}

fn build_telemetry_value(fi: u32, time_origin: f64, profile_reference: &Value) -> String {
    if let Some(template) = profile_reference
        .get("telemetryTemplate")
        .and_then(|v| v.as_str())
    {
        return template.replace("__TIME_ORIGIN__", &js_number(time_origin));
    }
    format!(
        "{{mt:{{}},m:{{me:1}},k:{{}},p:{{ulr:0,ps:1,f:1,rs:1,sc:1,vc:1}},st:{{h:0,f:1,kr:0}},ft:{{ae:null,ak:null,cdr:null,bf:null,fi:{fi}}}}}"
    )
}

/// 组装 82 个字段（保序）；未知 override 键返回 Err。
pub fn build_profile_fields(opts: &ProfileOptions) -> Result<IndexMap<String, Value>, String> {
    let reference = reference_profile();
    let profile_reference = reference
        .get("webProfile")
        .ok_or_else(|| "webProfile reference fields are missing".to_string())?;
    let reference_fields = profile_reference
        .get("fields")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "webProfile reference fields are missing".to_string())?;
    let mut fields: IndexMap<String, Value> = IndexMap::with_capacity(reference_fields.len());
    for (k, v) in reference_fields {
        fields.insert(k.clone(), v.clone());
    }

    let cookie = opts.document_cookie.as_deref().unwrap_or("");
    if cookie.contains("webBuild=6.32.2") {
        // JS 正则 /webBuild=6\.32\.2(?:;|$)/：前必须为 webBuild=，后为 ; 或串尾。
        let mut matched = false;
        let needle = "webBuild=6.32.2";
        let mut from = 0;
        while let Some(pos) = cookie[from..].find(needle) {
            let end = from + pos + needle.len();
            let next_ok = end == cookie.len() || cookie[end..].starts_with(';');
            if next_ok {
                matched = true;
                break;
            }
            from = end;
        }
        if matched {
            fields.insert("x1".into(), Value::String(WEB_BUILD_632_UA.into()));
        }
    }

    let timestamp_ms = opts.timestamp_ms;
    if timestamp_ms == 0 {
        return Err("integer option must be in [1, 9007199254740991]".to_string());
    }
    let ets = opts.ets;
    if ets == 0 {
        return Err("integer option must be in [1, 9007199254740991]".to_string());
    }
    let default_seed = profile_reference
        .get("i12Seed")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "webProfile reference i12Seed is missing".to_string())?;
    if default_seed > 255 {
        return Err("webProfile reference i12Seed must be in [0, 255]".to_string());
    }
    let i12_seed = opts.i12_seed.map(|v| v as u64).unwrap_or(default_seed);
    if i12_seed > 255 {
        return Err("integer option must be in [0, 255]".to_string());
    }
    let default_fi = profile_reference
        .get("telemetryFi")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "webProfile reference telemetryFi is missing".to_string())?;
    if default_fi > 1_000_000 {
        return Err("webProfile reference telemetryFi must be in [0, 1000000]".to_string());
    }
    let telemetry_fi = opts.telemetry_fi.map(|v| v as u64).unwrap_or(default_fi);
    if telemetry_fi > 1_000_000 {
        return Err("integer option must be in [0, 1000000]".to_string());
    }

    fields.insert("x44".into(), Value::String(timestamp_ms.to_string()));
    let x57 = match &opts.document_cookie {
        Some(cookie) => cookie.clone(),
        None => format!(
            "ets={ets}; domain=.xiaohongshu.com; path=/; max-age=2592000"
        ),
    };
    fields.insert("x57".into(), Value::String(x57));

    // JS 用 `profileReference.i12DynamicIndexes ?? I12_DYNAMIC_INDEXES`：
    // 只有缺失/null 才回退到默认索引，空数组保持为空（不替换任何 d 键）。
    let dynamic_indexes: Vec<u8> = profile_reference
        .get("i12DynamicIndexes")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .map(|x| {
                    let n = x.as_u64().ok_or_else(|| {
                        "webProfile reference i12DynamicIndexes must be unsigned integers".to_string()
                    })?;
                    if n > 255 {
                        return Err(format!(
                            "webProfile reference i12DynamicIndexes entry out of range: {n} > 255"
                        ));
                    }
                    Ok(n as u8)
                })
                .collect::<Result<Vec<u8>, String>>()
        })
        .transpose()?
        .unwrap_or_else(|| DEFAULT_I12_DYNAMIC_INDEXES.to_vec());
    let x83_template = fields
        .get("x83")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "webProfile reference x83 is missing".to_string())?;
    let x83 = build_i12_data(i12_seed, x83_template, &dynamic_indexes)?;
    fields.insert("x83".into(), Value::String(x83));

    let x84 = build_telemetry_value(telemetry_fi as u32, opts.time_origin, profile_reference);
    fields.insert("x84".into(), Value::String(x84));

    for (key, value) in &opts.fields {
        if !fields.contains_key(key) {
            return Err(format!("unsupported webProfile field: {key}"));
        }
        fields.insert(key.clone(), value.clone());
    }
    Ok(fields)
}

/// JSON 序列化（无空格）→ UTF-8 base64 → DES-ECB ZeroPadding → 小写 hex。
pub fn encode_profile_data(fields: &IndexMap<String, Value>) -> Result<String, String> {
    let serialized = serde_json::to_string(fields)
        .map_err(|e| format!("profile fields serialize failed: {e}"))?;
    let base64 = B64.encode(serialized.as_bytes());
    let cipher = encrypt_ecb_zero_padding(base64.as_bytes(), DES_KEY);
    Ok(to_hex_lower(&cipher))
}

/// 一步生成 profileData。
pub fn generate_profile_data(opts: &ProfileOptions) -> Result<String, String> {
    let fields = build_profile_fields(opts)?;
    encode_profile_data(&fields)
}

/// 从 Session 构造 profileData 输入（对齐 Python `profile_data_options`）。
pub fn profile_data_options(session: &Session) -> ProfileOptions {
    let reference = reference_profile();
    let offset = reference
        .get("webProfile")
        .and_then(|v| v.get("timeOriginOffsetMs"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let timestamp_ms = now_ms();
    let ets = session
        .cookies
        .iter()
        .find(|c| c.name == "ets")
        .and_then(|c| c.value.parse::<u64>().ok())
        .unwrap_or_else(|| normalize_ets_timestamp(session.loadts));
    ProfileOptions {
        fields: IndexMap::new(),
        timestamp_ms,
        ets,
        document_cookie: Some(session.document_cookie()),
        time_origin: session.loadts as f64 + offset,
        i12_seed: None,
        telemetry_fi: None,
    }
}
