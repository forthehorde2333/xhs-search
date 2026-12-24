//! 笔记详情接口与笔记 URL 解析。

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{err_msg, image_formats_value, num_of, text_of};
use crate::http::post_json_async;
use crate::session::Session;

const FEED_API: &str = "/api/sns/web/v1/feed";

/// 笔记详情（键序与 xhs-bridge.py 一致）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub title: String,
    pub desc: String,
    pub user: String,
    pub ip: String,
    pub r#type: String,
    pub liked: i64,
    pub collected: i64,
    pub comments: i64,
    pub images: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// 从笔记 URL 解析出的请求参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteRef {
    pub note_id: String,
    pub xsec_token: String,
    pub xsec_source: String,
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 解析笔记 URL：path 尾段为 note_id，query 取 xsec_token / xsec_source（缺省 pc_search）。
pub fn parse_note_url(url: &str) -> NoteRef {
    let without_fragment = url.split('#').next().unwrap_or(url);
    let (path, query) = match without_fragment.split_once('?') {
        Some((p, q)) => (p, q),
        None => (without_fragment, ""),
    };
    let note_id = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string();
    let mut xsec_token = String::new();
    let mut xsec_source = String::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode(k);
        let val = percent_decode(v);
        if key == "xsec_token" && xsec_token.is_empty() {
            xsec_token = val;
        } else if key == "xsec_source" && xsec_source.is_empty() {
            xsec_source = val;
        }
    }
    if xsec_source.is_empty() {
        xsec_source = "pc_search".to_string();
    }
    NoteRef {
        note_id,
        xsec_token,
        xsec_source,
    }
}

/// 把详情响应映射成 Note；无有效 card 时返回 None。
pub fn map_note(v: &Value) -> Option<Note> {
    let items = v
        .get("data")
        .and_then(|d| d.get("items"))
        .and_then(|i| i.as_array())?;
    let first = items.first()?.as_object()?;
    let card = first
        .get("note_card")
        .and_then(|c| c.as_object())
        .filter(|m| !m.is_empty())
        .unwrap_or(first);
    if card.is_empty() {
        return None;
    }
    let info = card.get("interact_info").and_then(|i| i.as_object());
    let user = card.get("user").and_then(|u| u.as_object());
    let images = card
        .get("image_list")
        .and_then(|l| l.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| {
                    let obj = item.as_object()?;
                    ["url_default", "urlDefault", "url"]
                        .iter()
                        .find_map(|k| {
                            obj.get(*k)
                                .and_then(|u| u.as_str())
                                .filter(|s| !s.is_empty())
                        })
                        .map(|s| s.to_string())
                })
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    let tags: Vec<String> = card
        .get("tag_list")
        .and_then(|t| t.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| {
                    item.as_object()
                        .and_then(|o| o.get("name").and_then(|n| n.as_str()))
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string())
                })
                .collect::<Vec<String>>()
        })
        .or_else(|| {
            card.get("hash_tag").and_then(|t| t.as_array()).map(|list| {
                list.iter()
                    .filter_map(|item| {
                        item.as_object()
                            .and_then(|o| o.get("name").and_then(|n| n.as_str()))
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string())
                    })
                    .collect::<Vec<String>>()
            })
        })
        .unwrap_or_default();
    Some(Note {
        title: text_of(card.get("title")).trim().to_string(),
        desc: text_of(card.get("desc")).trim().to_string(),
        user: user
            .and_then(|u| u.get("nickname"))
            .map(|x| text_of(Some(x)))
            .unwrap_or_default(),
        ip: text_of(card.get("ip_location")),
        r#type: text_of(card.get("type")),
        liked: num_of(info.and_then(|i| i.get("liked_count"))),
        collected: num_of(info.and_then(|i| i.get("collected_count"))),
        comments: num_of(info.and_then(|i| i.get("comment_count"))),
        images,
        tags,
    })
}

fn feed_body(note_id: &str, xsec_source: &str, xsec_token: &str) -> String {
    let mut m: IndexMap<&str, Value> = IndexMap::new();
    m.insert("source_note_id", Value::String(note_id.to_string()));
    m.insert("image_formats", image_formats_value());
    let mut extra = serde_json::Map::new();
    extra.insert("need_body_topic".to_string(), Value::String("1".to_string()));
    m.insert("extra", Value::Object(extra));
    m.insert("xsec_source", Value::String(xsec_source.to_string()));
    m.insert("xsec_token", Value::String(xsec_token.to_string()));
    serde_json::to_string(&m).expect("feed body serialize")
}

/// 取笔记详情（保留风控/登录失效错误类型）。
pub async fn get_note_typed(s: &mut Session, url: &str) -> Result<Note, crate::error::ApiError> {
    use crate::error::{ApiError, ErrorKind};
    let parsed = parse_note_url(url);
    let body = feed_body(&parsed.note_id, &parsed.xsec_source, &parsed.xsec_token);
    let v = crate::http::post_api_typed(s, FEED_API, &body).await?;
    map_note(&v).ok_or_else(|| ApiError {
        kind: ErrorKind::Business,
        code: v.get("code").and_then(|c| c.as_i64()),
        message: err_msg(&v, "detail: 空 note_card"),
        verify_type: None,
        verify_uuid: None,
    })
}

/// 取笔记详情。
pub async fn get_note(s: &mut Session, url: &str) -> Result<Note, String> {
    let parsed = parse_note_url(url);
    let body = feed_body(&parsed.note_id, &parsed.xsec_source, &parsed.xsec_token);
    let v = post_json_async(s, FEED_API, &body).await?;
    if v.get("success").and_then(|x| x.as_bool()) == Some(false) {
        return Err(err_msg(&v, "detail 失败"));
    }
    map_note(&v).ok_or_else(|| err_msg(&v, "detail: 空 note_card"))
}
