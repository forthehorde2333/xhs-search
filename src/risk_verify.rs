//! 显式 App 扫码解风控（/api/redcaptcha/v2/qr/*），永不自动调用，绝不模拟滑块轨迹。

use serde_json::{Value, json};

pub fn parse_qr_init(v: &Value) -> Result<String, String> {
    if let Some(code) = v.get("code").and_then(|c| c.as_i64()) {
        if code != 0 {
            let msg = v.get("msg").and_then(|m| m.as_str()).unwrap_or("");
            return Err(format!("二维码初始化被拒绝（code={code}）：{msg}"));
        }
    }
    let data = v.get("data").unwrap_or(v);
    for key in ["qrUrl", "qr_url", "qrcodeUrl"] {
        if let Some(u) = data.get(key).and_then(|s| s.as_str()).filter(|s| !s.is_empty()) {
            return Ok(u.to_string());
        }
    }
    if let Some(rid) = data.get("rid").and_then(|r| r.as_str()).filter(|s| !s.is_empty()) {
        return Ok(format!("https://www.xiaohongshu.com/redcaptcha/qr?rid={rid}"));
    }
    Err("二维码初始化响应缺少 qrUrl/rid 字段".to_string())
}

pub fn extract_rid(v: &Value) -> Option<String> {
    let data = v.get("data").unwrap_or(v);
    data.get("rid").and_then(|r| match r {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }).filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrScanState { Waiting, Passed, Failed }

pub fn parse_qr_status(v: &Value) -> QrScanState {
    let data = v.get("data").unwrap_or(v);
    let raw = data.get("status").or_else(|| v.get("status"));
    let code = match raw {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => s.parse::<i64>().unwrap_or(0),
        _ => 0,
    };
    match code {
        4 => QrScanState::Passed,
        3 | 5 | 6 => QrScanState::Failed,
        _ => QrScanState::Waiting,
    }
}

pub fn qr_init_body(verify_uuid: &str, verify_type: &str, verify_biz: &str) -> Value {
    let vt = verify_type.parse::<i64>().unwrap_or(124);
    let vb = verify_biz.parse::<i64>().unwrap_or(461);
    json!({
        "verifyType": vt,
        "verifyUuid": verify_uuid,
        "verifyBiz": vb,
        "sourceSite": "https://www.xiaohongshu.com/"
    })
}

pub fn qr_status_body(rid: &str) -> Value {
    json!({ "rid": rid })
}