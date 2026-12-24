//! 评论接口与评论映射。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{err_msg, num_of, text_of, urlencode};
use crate::http::get_json_async;
use crate::session::Session;

const COMMENT_PAGE_API: &str = "/api/sns/web/v2/comment/page";
const COMMENT_SUB_API: &str = "/api/sns/web/v2/comment/sub/page";
const IMAGE_FORMATS_JOINED: &str = "jpg,webp,avif";
/// 分页上限：防止服务端 cursor 不前进或无限 has_more 时死循环。
const MAX_COMMENT_PAGES: usize = 200;
const MAX_SUB_COMMENT_PAGES: usize = 200;

/// 楼中楼评论。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubComment {
    pub content: String,
    pub likes: i64,
    pub user: String,
}

/// 一级评论。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub content: String,
    pub likes: i64,
    pub ip: String,
    pub user: String,
    pub sub: Vec<SubComment>,
}

fn map_comment_row(c: &Value) -> Option<Comment> {
    let obj = c.as_object()?;
    let user = obj.get("user_info").and_then(|u| u.as_object());
    let subs = obj
        .get("sub_comments")
        .and_then(|s| s.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let so = s.as_object()?;
                    let su = so.get("user_info").and_then(|u| u.as_object());
                    Some(SubComment {
                        content: text_of(so.get("content")).trim().to_string(),
                        likes: num_of(so.get("like_count")),
                        user: su
                            .and_then(|u| u.get("nickname"))
                            .map(|x| text_of(Some(x)))
                            .unwrap_or_default(),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(Comment {
        content: text_of(obj.get("content")).trim().to_string(),
        likes: num_of(obj.get("like_count")),
        ip: text_of(obj.get("ip_location")),
        user: user
            .and_then(|u| u.get("nickname"))
            .map(|x| text_of(Some(x)))
            .unwrap_or_default(),
        sub: subs,
    })
}

fn map_comment_rows(rows: &[Value]) -> Vec<Comment> {
    let mut out: Vec<Comment> = rows.iter().filter_map(map_comment_row).collect();
    out.sort_by(|a, b| b.likes.cmp(&a.likes));
    out
}

/// 把响应里的 data.comments 映射成评论列表（按 likes 降序稳定排序）。
pub fn map_comments(v: &Value) -> Vec<Comment> {
    let rows = v
        .get("data")
        .and_then(|d| d.get("comments"))
        .and_then(|c| c.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    map_comment_rows(rows)
}

fn cursor_of(data: &Value) -> Option<String> {
    match data.get("cursor") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(other) => Some(other.to_string()),
    }
}

/// 计算下一页 cursor：has_more 为 false、缺 cursor、或 cursor 不前进时返回 None（终止）。
fn next_cursor(has_more: bool, data: Option<&Value>, cursor: &str) -> Option<String> {
    if !has_more {
        return None;
    }
    let next = data.and_then(cursor_of)?;
    if next == cursor {
        return None;
    }
    Some(next)
}

async fn expand_sub_comments(
    s: &mut Session,
    row: &mut Value,
    note_id: &str,
    xsec_token: &str,
) -> Result<(), String> {
    let Some(obj) = row.as_object() else {
        return Ok(());
    };
    let root_id = text_of(obj.get("id"));
    if root_id.is_empty() {
        return Err("comments: 一级评论缺 id".to_string());
    }
    let mut subs: Vec<Value> = obj
        .get("sub_comments")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut cursor = text_of(obj.get("sub_comment_cursor"));
    for _ in 0..MAX_SUB_COMMENT_PAGES {
        let query = urlencode(&[
            ("note_id", note_id),
            ("root_comment_id", root_id.as_str()),
            ("num", "10"),
            ("cursor", cursor.as_str()),
            ("image_formats", IMAGE_FORMATS_JOINED),
            ("top_comment_id", ""),
            ("xsec_token", xsec_token),
        ]);
        let api = format!("{COMMENT_SUB_API}?{query}");
        let v = get_json_async(s, &api).await?;
        if v.get("success").and_then(|x| x.as_bool()) == Some(false) {
            return Err(err_msg(&v, "comments sub 失败"));
        }
        let data = v.get("data");
        if let Some(arr) = data
            .and_then(|d| d.get("comments"))
            .and_then(|c| c.as_array())
        {
            subs.extend(arr.iter().cloned());
        }
        let has_more = data
            .and_then(|d| d.get("has_more"))
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        let Some(next) = next_cursor(has_more, data, &cursor) else {
            break;
        };
        cursor = next;
    }
    if let Some(obj) = row.as_object_mut() {
        obj.insert("sub_comments".to_string(), Value::Array(subs));
    }
    Ok(())
}

/// 只取第一页一级评论（typed 版：保留风控/登录失效错误类型，请求 1 次）。
pub async fn get_comments_first_page_typed(
    s: &mut Session,
    url: &str,
) -> Result<Vec<Comment>, crate::error::ApiError> {
    let parsed = super::parse_note_url(url);
    let query = urlencode(&[
        ("note_id", parsed.note_id.as_str()),
        ("cursor", ""),
        ("top_comment_id", ""),
        ("image_formats", IMAGE_FORMATS_JOINED),
        ("xsec_token", parsed.xsec_token.as_str()),
    ]);
    let api = format!("{COMMENT_PAGE_API}?{query}");
    let v = crate::http::get_api_typed(s, &api).await?;
    let rows = v
        .get("data")
        .and_then(|d| d.get("comments"))
        .and_then(|c| c.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    Ok(map_comment_rows(rows))
}

/// 只取第一页一级评论（cursor=""，请求 1 次，不翻页也不挖楼中楼），按 likes 降序。
pub async fn get_comments_first_page(s: &mut Session, url: &str) -> Result<Vec<Comment>, String> {
    get_comments_first_page_typed(s, url)
        .await
        .map_err(|e| e.message)
}

/// 取一条笔记的全部评论（含楼中楼），按 likes 降序。
pub async fn get_comments(s: &mut Session, url: &str) -> Result<Vec<Comment>, String> {
    let parsed = super::parse_note_url(url);
    let note_id = parsed.note_id.as_str();
    let xsec_token = parsed.xsec_token.as_str();

    let mut all_rows: Vec<Value> = Vec::new();
    let mut cursor = String::new();
    for _ in 0..MAX_COMMENT_PAGES {
        let query = urlencode(&[
            ("note_id", note_id),
            ("cursor", cursor.as_str()),
            ("top_comment_id", ""),
            ("image_formats", IMAGE_FORMATS_JOINED),
            ("xsec_token", xsec_token),
        ]);
        let api = format!("{COMMENT_PAGE_API}?{query}");
        let v = get_json_async(s, &api).await?;
        if v.get("success").and_then(|x| x.as_bool()) == Some(false) {
            return Err(err_msg(&v, "comments 失败"));
        }
        let data = v.get("data");
        let Some(comments) = data
            .and_then(|d| d.get("comments"))
            .and_then(|c| c.as_array())
        else {
            break;
        };
        let has_more = data
            .and_then(|d| d.get("has_more"))
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        let next = next_cursor(has_more, data, &cursor);
        for c in comments {
            let mut row = c.clone();
            let sub_more = row
                .get("sub_comment_has_more")
                .and_then(|x| x.as_bool())
                .unwrap_or(false);
            if sub_more {
                expand_sub_comments(s, &mut row, note_id, xsec_token).await?;
            }
            all_rows.push(row);
        }
        let Some(next) = next else {
            break;
        };
        cursor = next;
    }
    Ok(map_comment_rows(&all_rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn next_cursor_terminates_on_no_more_missing_or_stuck_cursor() {
        let d = json!({"cursor": "abc", "has_more": true});
        assert_eq!(next_cursor(true, Some(&d), "prev").as_deref(), Some("abc"));
        assert_eq!(next_cursor(false, Some(&d), "prev"), None);
        assert_eq!(next_cursor(true, Some(&d), "abc"), None);
        assert_eq!(next_cursor(true, Some(&json!({})), "prev"), None);
        assert_eq!(next_cursor(true, Some(&json!({"cursor": ""})), "prev"), None);
        assert_eq!(next_cursor(true, None, "prev"), None);
    }

    #[test]
    fn cursor_of_handles_number_and_null() {
        assert_eq!(cursor_of(&json!({"cursor": 123})).as_deref(), Some("123"));
        assert_eq!(cursor_of(&json!({"cursor": null})), None);
        assert_eq!(cursor_of(&json!({"cursor": ""})), None);
    }

    #[test]
    fn page_limits_are_bounded() {
        assert_eq!(MAX_COMMENT_PAGES, 200);
        assert_eq!(MAX_SUB_COMMENT_PAGES, 200);
    }
}
