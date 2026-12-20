//! b1 生成：`custom_b64_xs(utf8(RC4(JSON.stringify(19 字段 mini))))`。
//!
//! 对齐 `xhs_core/js/b1.js` 的 `buildMiniFields` / `formatTelemetry` /
//! `encodeB1FromMini`（RC4 key `xhswebmplfbt`）。

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::sign::xs::custom_b64_xs;

const B1_RC4_KEY: &[u8] = b"xhswebmplfbt";

pub const DEFAULT_X37: &str = "0|0|0|0|0|0|0|0|0|1|0|0|1|0|0|0|0|1|1|0|0|0|0|0";
pub const DEFAULT_X38: &str =
    "0|0|1|0|1|0|0|0|0|0|1|0|1|0|1|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0";
pub const DEFAULT_X82: &str = "1|_BHjFmfUMEtxhI|_AUuXfEG27Xa3x|__xhsPendingNotePoint25300ReportMap|__xhsReportedNotePoint25300RecordMap|setImDebugMode|anti_hp_sign_config|__rap_app_id__|__rap_report__|__rap_last_sign_cost__|__rap_last_transform_cost__|__rap_hijack_installed__|__ed1a7dddf7c818e4bd|__hp_xhs_search_input_state__|__h";
pub const DEFAULT_X39: u32 = 22;
pub const DEFAULT_X45: &str = "__SEC_CAV__1-1-1-1-1|";
pub const DEFAULT_X50: &str = "131,88,103";

/// b1 生成输入（对应 `b1.js` 的 options 对象与 Python `B1RuntimeState.to_b1_options`）。
#[derive(Debug, Clone)]
pub struct B1Options {
    pub now: u64,
    pub frame_count: u32,
    pub x39: u32,
    pub x50: String,
    pub sec_canvas: String,
    pub window_keys: Vec<String>,
    pub telemetry_profile: String,
    pub time_origin: f64,
    pub mouse: IndexMap<String, i64>,
    pub keyboard: IndexMap<String, i64>,
    pub page: IndexMap<String, i64>,
    pub state: IndexMap<String, i64>,
    pub features: Value,
    pub overrides: IndexMap<String, String>,
}

impl Default for B1Options {
    fn default() -> Self {
        Self {
            now: 0,
            frame_count: 2,
            x39: DEFAULT_X39,
            x50: DEFAULT_X50.to_string(),
            sec_canvas: DEFAULT_X45.to_string(),
            window_keys: Vec::new(),
            telemetry_profile: "active".to_string(),
            time_origin: 0.0,
            mouse: IndexMap::new(),
            keyboard: IndexMap::new(),
            page: IndexMap::new(),
            state: IndexMap::new(),
            features: json!({}),
            overrides: IndexMap::new(),
        }
    }
}

fn js_number(x: f64) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    x.to_string()
}

fn js_value(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                js_number(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn merge_map(defaults: &[(&str, i64)], input: &IndexMap<String, i64>) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = Vec::with_capacity(defaults.len() + input.len());
    for (k, v) in defaults {
        out.push(((*k).to_string(), input.get(*k).copied().unwrap_or(*v)));
    }
    for (k, v) in input {
        if !defaults.iter().any(|(dk, _)| dk == k) {
            out.push((k.clone(), *v));
        }
    }
    out
}

fn map_text(entries: &[(String, i64)]) -> String {
    entries
        .iter()
        .map(|(k, v)| format!("{}:{}", k, v))
        .collect::<Vec<_>>()
        .join(",")
}

fn feature_or(features: &Value, key: &str, default: Value) -> Value {
    match features.as_object() {
        Some(obj) => obj.get(key).cloned().unwrap_or(default),
        None => default,
    }
}

/// 对应 b1.js 的 `formatTelemetry`（active/legacy-active 与其它 profile 两套默认值）。
pub fn format_telemetry(opts: &B1Options) -> String {
    let active = opts.telemetry_profile == "active" || opts.telemetry_profile == "legacy-active";
    let mouse_defaults: &[(&str, i64)] = if active {
        &[("me", 50), ("mm", 50), ("md", 1), ("mu", 1), ("c", 1)]
    } else {
        &[]
    };
    let page_defaults: &[(&str, i64)] = if active {
        &[
            ("ulr", 1),
            ("ps", 1),
            ("f", 3),
            ("b", 3),
            ("vc", 0),
            ("rs", 1),
            ("sc", 0),
        ]
    } else {
        &[("ulr", 2), ("ps", 1)]
    };
    let state_defaults: &[(&str, i64)] = &[("h", 0), ("f", 1), ("kr", 0)];
    let mouse = merge_map(mouse_defaults, &opts.mouse);
    let page = merge_map(page_defaults, &opts.page);
    let state = merge_map(state_defaults, &opts.state);
    let keyboard: Vec<(String, i64)> = opts.keyboard.iter().map(|(k, v)| (k.clone(), *v)).collect();
    let features = opts.features.as_object().cloned().unwrap_or_else(Map::new);
    let features_ref = Value::Object(features);
    let (ae, ak, cdr, bf, fi) = if active {
        (
            feature_or(&features_ref, "ae", json!(3.3656015629507223)),
            feature_or(&features_ref, "ak", json!(6.231183732330187)),
            feature_or(&features_ref, "cdr", json!(0.4096814442007536)),
            feature_or(
                &features_ref,
                "bf",
                json!({"ar": 0.6210873146622735, "fr": 7.158084478545331}),
            ),
            feature_or(&features_ref, "fi", json!(2151.1)),
        )
    } else {
        (
            feature_or(&features_ref, "ae", Value::Null),
            feature_or(&features_ref, "ak", Value::Null),
            feature_or(&features_ref, "cdr", Value::Null),
            feature_or(&features_ref, "bf", Value::Null),
            feature_or(&features_ref, "fi", Value::Null),
        )
    };
    let bf_text = if bf.is_null() {
        "null".to_string()
    } else {
        format!("{{ar:{},fr:{}}}", js_value(&bf["ar"]), js_value(&bf["fr"]))
    };
    format!(
        "{{mt:{{to:{}}},m:{{{}}},k:{{{}}},p:{{{}}},st:{{{}}},ft:{{ae:{},ak:{},cdr:{},bf:{},fi:{}}}}}",
        js_number(opts.time_origin),
        map_text(&mouse),
        map_text(&keyboard),
        map_text(&page),
        map_text(&state),
        js_value(&ae),
        js_value(&ak),
        js_value(&cdr),
        bf_text,
        js_value(&fi),
    )
}

/// 按 JS `String.slice` 语义按 UTF-16 code unit 截断（在字符边界停止）。
fn slice_utf16_units(s: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for ch in s.chars() {
        let len = ch.len_utf16();
        if units + len > max_units {
            break;
        }
        out.push(ch);
        units += len;
    }
    out
}

fn rc4_utf8(plain: &str, key: &[u8]) -> Vec<u8> {
    let mut state = [0u8; 256];
    for (i, slot) in state.iter_mut().enumerate() {
        *slot = i as u8;
    }
    let mut j = 0usize;
    for i in 0..256 {
        j = (j + state[i] as usize + key[i % key.len()] as usize) & 0xff;
        state.swap(i, j);
    }
    let mut i = 0usize;
    let mut j = 0usize;
    let mut units: Vec<u16> = Vec::with_capacity(plain.len());
    for unit in plain.encode_utf16() {
        i = (i + 1) & 0xff;
        j = (j + state[i] as usize) & 0xff;
        state.swap(i, j);
        let k = state[(state[i] as usize + state[j] as usize) & 0xff];
        units.push(unit ^ k as u16);
    }
    String::from_utf16_lossy(&units).into_bytes()
}

/// 19 字段 mini 的键序（与 b1.js 的 MINI_FIELD_KEYS 一致）。
const MINI_FIELD_KEYS: [&str; 19] = [
    "x33", "x34", "x35", "x36", "x37", "x38", "x39", "x42", "x43", "x44", "x45", "x46", "x48",
    "x49", "x50", "x51", "x52", "x82", "x84",
];

/// 生成 19 字段 mini（保序，overrides 只覆盖已知键；未知键按 orderedMiniFields 丢弃）。
pub fn build_mini_fields(opts: &B1Options) -> Vec<(&'static str, String)> {
    let window_raw = format!("1|{}", opts.window_keys.join("|"));
    let x82 = slice_utf16_units(&window_raw, 300);
    let mut fields: Vec<(&'static str, String)> = vec![
        ("x33", "0".to_string()),
        ("x34", "0".to_string()),
        ("x35", "0".to_string()),
        ("x36", opts.frame_count.to_string()),
        ("x37", DEFAULT_X37.to_string()),
        ("x38", DEFAULT_X38.to_string()),
        ("x39", opts.x39.to_string()),
        ("x42", "3.5.6".to_string()),
        ("x43", "Canvas not supported".to_string()),
        ("x44", opts.now.to_string()),
        ("x45", opts.sec_canvas.clone()),
        ("x46", "false".to_string()),
        ("x48", String::new()),
        ("x49", "{list:[],type:}".to_string()),
        ("x50", opts.x50.clone()),
        ("x51", String::new()),
        ("x52", String::new()),
        ("x82", x82),
        ("x84", format_telemetry(opts)),
    ];
    for (k, v) in &opts.overrides {
        if let Some(slot) = fields.iter_mut().find(|(key, _)| *key == k.as_str()) {
            slot.1 = v.clone();
        }
    }
    debug_assert_eq!(fields.len(), MINI_FIELD_KEYS.len());
    fields
}

/// 生成 b1：mini JSON → RC4(`xhswebmplfbt`) → 自定义 Base64(ALPHABET_XS)。
pub fn generate_b1(opts: &B1Options) -> String {
    let fields = build_mini_fields(opts);
    let mut plain = String::from("{");
    for (idx, (k, v)) in fields.iter().enumerate() {
        if idx > 0 {
            plain.push(',');
        }
        plain.push('"');
        plain.push_str(k);
        plain.push_str("\":");
        plain.push_str(&serde_json::to_string(v).expect("json value"));
    }
    plain.push('}');
    let encrypted = rc4_utf8(&plain, B1_RC4_KEY);
    custom_b64_xs(&encrypted)
}
