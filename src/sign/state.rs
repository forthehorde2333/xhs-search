//! 参考设备状态：从编译进二进制的 `assets/reference_profile.json` 读取 `b1Reference`
//! （以及可选的 `b1Profiles[name]`），组装 `B1Options`。

use indexmap::IndexMap;
use serde_json::Value;

use crate::sign::b1::{B1Options, DEFAULT_X39, DEFAULT_X50};
use crate::signcfg::REFERENCE_PROFILE_JSON;

fn reference_profile() -> Value {
    serde_json::from_str(REFERENCE_PROFILE_JSON).expect("invalid reference_profile.json")
}

/// JS 的 `String(number)` 格式（Python `str(float)` 与 Rust `Display` 在本资产取值上一致）。
fn js_number(x: f64) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    x.to_string()
}

fn map_from(v: Option<&Value>) -> IndexMap<String, i64> {
    let mut out = IndexMap::new();
    if let Some(obj) = v.and_then(|x| x.as_object()) {
        for (k, val) in obj {
            if let Some(i) = val.as_i64() {
                out.insert(k.clone(), i);
            }
        }
    }
    out
}

fn str_from(v: Option<&Value>) -> String {
    v.and_then(|x| x.as_str()).unwrap_or("").to_string()
}

/// 按 Python `B1RuntimeState.reference(started_at, profile_name)` 组装 B1Options。
pub fn b1_reference_named(started_at: u64, profile_name: &str) -> Result<B1Options, String> {
    let profile = reference_profile();
    let mut value = profile
        .get("b1Reference")
        .and_then(|v| v.as_object())
        .cloned()
        .ok_or_else(|| "reference_profile.json missing b1Reference".to_string())?;
    if !profile_name.is_empty() {
        let profiles = profile.get("b1Profiles").and_then(|v| v.as_object());
        let named = profiles
            .and_then(|p| p.get(profile_name))
            .and_then(|v| v.as_object())
            .ok_or_else(|| {
                let available: Vec<String> = profiles
                    .map(|p| p.keys().cloned().collect())
                    .unwrap_or_default();
                format!(
                    "unknown PC b1 profile {:?}; available: {}",
                    profile_name,
                    if available.is_empty() {
                        "(none)".to_string()
                    } else {
                        available.join(", ")
                    }
                )
            })?;
        for (k, v) in named {
            value.insert(k.clone(), v.clone());
        }
    }
    let frame_count = value
        .get("frameCount")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "b1Reference.frameCount missing".to_string())? as u32;
    let x39 = value
        .get("x39")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32)
        .unwrap_or(DEFAULT_X39);
    let x50 = value
        .get("x50")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| DEFAULT_X50.to_string());
    let sec_canvas = str_from(value.get("secCanvas"));
    let offset = value
        .get("timeOriginOffsetMs")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let time_origin = started_at as f64 + offset;
    let telemetry_profile = value
        .get("telemetryProfile")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("active")
        .to_string();
    let window_keys: Vec<String> = value
        .get("selectedGlobalNames")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut overrides: IndexMap<String, String> = IndexMap::new();
    if let Some(obj) = value.get("overrides").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            let text = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            overrides.insert(k.clone(), text);
        }
    }
    for key in ["x37", "x38", "x82"] {
        if let Some(v) = value.get(key) {
            let text = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            overrides.insert(key.to_string(), text);
        }
    }
    let template = value
        .get("telemetryTemplate")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !template.is_empty() {
        overrides.insert(
            "x84".to_string(),
            template.replace("__TIME_ORIGIN__", &js_number(time_origin)),
        );
    }
    overrides.insert("x36".to_string(), frame_count.to_string());
    let features = value
        .get("features")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    Ok(B1Options {
        // 缺省用会话起始时刻；调用方生成 b1 前应按签名时间设置 now。
        now: started_at,
        frame_count,
        x39,
        x50,
        sec_canvas,
        window_keys,
        telemetry_profile,
        time_origin,
        mouse: map_from(value.get("mouse")),
        keyboard: map_from(value.get("keyboard")),
        page: map_from(value.get("page")),
        state: map_from(value.get("state")),
        features,
        overrides,
    })
}

/// 读取 `b1Reference` 参考状态（首版不传 profile 名）。
pub fn b1_reference(started_at: u64) -> B1Options {
    b1_reference_named(started_at, "").expect("invalid b1Reference in reference_profile.json")
}
