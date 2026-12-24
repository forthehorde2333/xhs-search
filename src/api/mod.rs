//! 业务接口（搜索 / 详情 / 评论 / 当前用户）与 JSON 映射。

pub mod comment;
pub mod feed;
pub mod search;
pub mod user;

pub use comment::{
    Comment, SubComment, get_comments, get_comments_first_page, get_comments_first_page_typed,
    map_comments,
};
pub use feed::{Note, NoteRef, get_note, get_note_typed, map_note, parse_note_url};
pub use search::{SearchRow, map_search_items, search_notes, search_notes_typed};
pub use user::user_me;

use serde_json::Value;

/// 小红书互动数转整数：只保留数字字符（'1.2万' → 12），空 → 0。
pub fn num(v: &Value) -> i64 {
    let text = match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return 0;
    }
    // 溢出时饱和到 i64::MAX，而不是静默返回 0。
    digits.parse::<i64>().unwrap_or(i64::MAX)
}

pub(crate) fn num_of(v: Option<&Value>) -> i64 {
    v.map(num).unwrap_or(0)
}

/// 把 JSON 标量转成文本（None/null → 空串）。
pub(crate) fn text_of(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

pub(crate) fn image_formats_value() -> Value {
    Value::Array(
        ["jpg", "webp", "avif"]
            .iter()
            .map(|s| Value::String((*s).to_string()))
            .collect(),
    )
}

/// 从响应里取 msg（截 200 字符），缺省用 fallback。
pub(crate) fn err_msg(v: &Value, fallback: &str) -> String {
    let msg = v
        .get("msg")
        .and_then(|m| m.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            v.get("data")
                .and_then(|d| d.get("msg"))
                .and_then(|m| m.as_str())
                .filter(|s| !s.is_empty())
        });
    match msg {
        Some(m) => m.chars().take(200).collect(),
        None => fallback.to_string(),
    }
}

/// 10 进制转 36 进制（小写）。
pub fn int_to_base36(mut n: u128) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".to_string();
    }
    let mut buf = Vec::new();
    while n > 0 {
        buf.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    buf.reverse();
    String::from_utf8(buf).expect("base36 ascii")
}

/// 生成 UUIDv4（小写连字符格式）。
pub fn uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    rand::fill(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let mut out = String::with_capacity(36);
    for (i, b) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// 按 Python urlencode(doseq=True) 口径编码：空格→'+'，unreserved 保留，其余 %XX。
pub fn urlencode(pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        out.push_str(&quote_plus(k));
        out.push('=');
        out.push_str(&quote_plus(v));
    }
    out
}

fn quote_plus(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b' ' => out.push('+'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
