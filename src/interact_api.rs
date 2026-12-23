//! 主站评论与互动（写操作）表单构造与执行。

use serde_json::{Value, json};

use crate::error::ApiError;
use crate::http::post_api_typed;
use crate::session::Session;

fn non_blank(s: &str) -> bool { !s.trim().is_empty() }

pub fn comment_payload(note_id: &str, text: &str, reply: Option<&str>) -> Result<Value, String> {
    if !non_blank(note_id) {
        return Err("note_id 不能为空".to_string());
    }
    if !non_blank(text) {
        return Err("评论内容不能为空或全为空白".to_string());
    }
    if text.chars().count() > 1000 {
        return Err("评论内容不能超过 1000 字".to_string());
    }
    let mut m = serde_json::Map::new();
    m.insert("note_id".to_string(), Value::String(note_id.to_string()));
    m.insert("content".to_string(), Value::String(text.to_string()));
    m.insert("at_users".to_string(), json!([]));
    if let Some(r) = reply.filter(|s| !s.trim().is_empty()) {
        m.insert("target_comment_id".to_string(), Value::String(r.to_string()));
    }
    Ok(Value::Object(m))
}

pub fn delete_comment_payload(note_id: &str, comment_id: &str) -> Result<Value, String> {
    if !non_blank(note_id) || !non_blank(comment_id) {
        return Err("note_id 与 comment_id 均不能为空".to_string());
    }
    Ok(json!({ "note_id": note_id, "comment_id": comment_id }))
}

pub fn note_like_payload(note_id: &str) -> Result<Value, String> {
    if !non_blank(note_id) {
        return Err("note_id 不能为空".to_string());
    }
    Ok(json!({ "note_oid": note_id }))
}

pub fn note_fav_payload(note_id: &str) -> Result<Value, String> {
    if !non_blank(note_id) {
        return Err("note_id 不能为空".to_string());
    }
    Ok(json!({ "note_id": note_id }))
}

pub fn comment_like_payload(note_id: &str, comment_id: &str) -> Result<Value, String> {
    if !non_blank(note_id) || !non_blank(comment_id) {
        return Err("note_id 与 comment_id 均不能为空".to_string());
    }
    Ok(json!({ "note_id": note_id, "comment_id": comment_id }))
}

pub async fn exec_write_post(session: &mut Session, endpoint: &str, payload: &Value) -> Result<Value, ApiError> {
    let body = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
    post_api_typed(session, endpoint, &body).await
}
