//! 搜索接口与结果行映射。

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{err_msg, image_formats_value, int_to_base36, num_of, text_of, uuid_v4};
use crate::http::post_json_async;
use crate::session::Session;
use crate::state::now_ms;

const SEARCH_API: &str = "/api/sns/web/v2/search/notes";

/// 搜索结果行（键序与 xhs-bridge.py 一致）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchRow {
    pub id: String,
    pub share: String,
    pub title: String,
    pub user: String,
    pub r#type: String,
    pub liked: i64,
    pub collected: i64,
    pub comments: i64,
    pub images: usize,
}

/// 把响应里的 data.items 映射成搜索结果行。
pub fn map_search_items(v: &Value) -> Vec<SearchRow> {
    let items = v
        .get("data")
        .and_then(|d| d.get("items"))
        .and_then(|i| i.as_array());
    let Some(items) = items else {
        return Vec::new();
    };
    let empty = serde_json::Map::new();
    let mut out = Vec::with_capacity(items.len());
    for row in items {
        let Some(row_obj) = row.as_object() else {
            continue;
        };
        let card = row_obj
            .get("note_card")
            .and_then(|c| c.as_object())
            .filter(|m| !m.is_empty())
            .unwrap_or(&empty);
        let user = card.get("user").and_then(|u| u.as_object());
        let info = card.get("interact_info").and_then(|i| i.as_object());
        let images = card
            .get("image_list")
            .and_then(|l| l.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        out.push(SearchRow {
            id: text_of(row_obj.get("id")),
            share: text_of(row_obj.get("xsec_token")),
            title: text_of(card.get("display_title")).trim().to_string(),
            user: user
                .and_then(|u| u.get("nickname"))
                .map(|x| text_of(Some(x)))
                .unwrap_or_default(),
            r#type: text_of(card.get("type")),
            liked: num_of(info.and_then(|i| i.get("liked_count"))),
            collected: num_of(info.and_then(|i| i.get("collected_count"))),
            comments: num_of(info.and_then(|i| i.get("comment_count"))),
            images,
        });
    }
    out
}

fn search_body(keyword: &str, page: u32, search_id: &str, session_id: &str) -> String {
    let mut m: IndexMap<&str, Value> = IndexMap::new();
    m.insert("keyword", Value::String(keyword.to_string()));
    m.insert("page", Value::from(page));
    m.insert("page_size", Value::from(20));
    m.insert("search_id", Value::String(search_id.to_string()));
    m.insert("sort", Value::String("general".to_string()));
    m.insert("note_type", Value::from(0));
    m.insert("ext_flags", Value::Array(Vec::new()));
    m.insert("geo", Value::String(String::new()));
    m.insert("image_formats", image_formats_value());
    m.insert("session_id", Value::String(session_id.to_string()));
    serde_json::to_string(&m).expect("search body serialize")
}

/// 搜索笔记（typed 版）：保留风控/登录失效 ApiError 类型，供 MCP 等需要熔断判定的只读调用使用。
pub async fn search_notes_typed(
    s: &mut Session,
    keyword: &str,
    count: usize,
) -> Result<Vec<SearchRow>, crate::error::ApiError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let search_id = int_to_base36(
        ((now_ms() as u128) << 64) + (rand::random_range(0..0x7ffffffe_u64) as u128),
    );
    let mut out: Vec<SearchRow> = Vec::new();
    let mut page: u32 = 1;
    while out.len() < count {
        let body = search_body(keyword, page, &search_id, &uuid_v4());
        let v = crate::http::post_api_typed(s, SEARCH_API, &body).await?;
        let data = v.get("data");
        let items = data.and_then(|d| d.get("items")).and_then(|i| i.as_array());
        let Some(items) = items else {
            break;
        };
        if items.is_empty() {
            break;
        }
        out.extend(map_search_items(&v));
        let has_more = data
            .and_then(|d| d.get("has_more"))
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        if !has_more {
            break;
        }
        page += 1;
    }
    out.truncate(count);
    Ok(out)
}

/// 搜索笔记：翻页累计到 count 条或 has_more=false。
pub async fn search_notes(
    s: &mut Session,
    keyword: &str,
    count: usize,
) -> Result<Vec<SearchRow>, String> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let search_id = int_to_base36(
        ((now_ms() as u128) << 64) + (rand::random_range(0..0x7ffffffe_u64) as u128),
    );
    let mut out: Vec<SearchRow> = Vec::new();
    let mut page: u32 = 1;
    while out.len() < count {
        let body = search_body(keyword, page, &search_id, &uuid_v4());
        let v = post_json_async(s, SEARCH_API, &body).await?;
        if v.get("success").and_then(|x| x.as_bool()) == Some(false) {
            return Err(err_msg(&v, "search 失败"));
        }
        let data = v.get("data");
        let items = data
            .and_then(|d| d.get("items"))
            .and_then(|i| i.as_array());
        let Some(items) = items else {
            break;
        };
        if items.is_empty() {
            break;
        }
        out.extend(map_search_items(&v));
        let has_more = data
            .and_then(|d| d.get("has_more"))
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        if !has_more {
            break;
        }
        page += 1;
    }
    out.truncate(count);
    Ok(out)
}
