//! x-s 信封（`XYS_...`）：`"XYS_" + b64_xs(utf8(JSON({x0,x1,x2,x3,x4,[x5],[x6],[x7]})))`。
//!
//! 对齐 `xhs_core/js/sign.js` 的 `encodeXs` 与 `b64XS`；首版无 webSsk，只带 x5。

/// xs 信封自定义 Base64 字母表（与 sign.js 的 ALPHABET_XS 一致）。
pub const ALPHABET_XS: &[u8; 64] =
    b"ZmserbBoHQtNP+wOcza/LpngG8yJq42KWYj0DSfdikx3VT16IlUAFM97hECvuRX5";

/// `encode_xs` 的可选输入。
#[derive(Debug, Clone, Default)]
pub struct XsOptions {
    /// x0：缺省或空串时用 `"4.4.3"`。
    pub sign_version: Option<String>,
    /// x1：缺省或空串时用 `"xhs-pc-web"`。
    pub app_id: Option<String>,
    /// x2：缺省或空串时用 `"Windows"`。
    pub platform: Option<String>,
    /// x5：`md5(api + data)` 的小写 hex；仅 `appId == "xhs-pc-web"` 时传入。
    pub x5: Option<String>,
    /// x6：webSsk 激活后的 `encSskSign`（首版不出现）。
    pub x6: Option<serde_json::Value>,
    /// x7：webSsk 激活后的 `encSsk`（首版不出现）。
    pub x7: Option<serde_json::Value>,
}

/// 自定义 Base64（对应 sign.js 的 `b64XS` / xs_common.js 的 `b64Custom`）。
pub fn custom_b64_xs(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied();
        let b2 = chunk.get(2).copied();
        out.push(ALPHABET_XS[(b0 >> 2) as usize] as char);
        out.push(ALPHABET_XS[(((b0 & 3) << 4) | (b1.unwrap_or(0) >> 4)) as usize] as char);
        let Some(b1) = b1 else {
            out.push_str("==");
            break;
        };
        out.push(ALPHABET_XS[(((b1 & 15) << 2) | (b2.unwrap_or(0) >> 6)) as usize] as char);
        let Some(b2) = b2 else {
            out.push('=');
            break;
        };
        out.push(ALPHABET_XS[(b2 & 63) as usize] as char);
    }
    out
}

/// 计算 x-s 的 x4 标签，对齐 `sign.js` 的
/// `dataIn == null || dataIn === '' ? '' : (typeof dataIn === 'object' ? 'object' : 'string')`。
/// Rust 侧签名入参是序列化后的字符串：空数据（GET）为 `""`，JSON object 为 `"object"`，
/// 其余非空字符串为 `"string"`。
pub fn x4_label(data: &str) -> &'static str {
    if data.is_empty() {
        return "";
    }
    match serde_json::from_str::<serde_json::Value>(data) {
        Ok(serde_json::Value::Object(_)) | Ok(serde_json::Value::Array(_)) => "object",
        _ => "string",
    }
}

fn non_empty_or(v: &Option<String>, fallback: &str) -> String {
    match v {
        Some(s) if !s.is_empty() => s.clone(),
        _ => fallback.to_string(),
    }
}

/// 构造 x-s 信封。字段顺序固定为 x0,x1,x2,x3,x4，再按需追加 x5,x6,x7。
pub fn encode_xs(x3: &str, x4: &str, opts: &XsOptions) -> String {
    let mut json = String::from("{");
    let push_str = |json: &mut String, key: &str, value: &str| {
        if json.len() > 1 {
            json.push(',');
        }
        json.push('"');
        json.push_str(key);
        json.push_str("\":");
        json.push_str(&serde_json::to_string(value).expect("json string"));
    };
    let x0 = non_empty_or(&opts.sign_version, "4.4.3");
    let x1 = non_empty_or(&opts.app_id, "xhs-pc-web");
    let x2 = non_empty_or(&opts.platform, "Windows");
    push_str(&mut json, "x0", &x0);
    push_str(&mut json, "x1", &x1);
    push_str(&mut json, "x2", &x2);
    push_str(&mut json, "x3", x3);
    push_str(&mut json, "x4", x4);
    if let Some(x5) = &opts.x5 {
        push_str(&mut json, "x5", x5);
    }
    if let Some(x6) = &opts.x6 {
        if json.len() > 1 {
            json.push(',');
        }
        json.push_str("\"x6\":");
        json.push_str(&serde_json::to_string(x6).expect("json x6"));
    }
    if let Some(x7) = &opts.x7 {
        if json.len() > 1 {
            json.push(',');
        }
        json.push_str("\"x7\":");
        json.push_str(&serde_json::to_string(x7).expect("json x7"));
    }
    json.push('}');
    format!("XYS_{}", custom_b64_xs(json.as_bytes()))
}
