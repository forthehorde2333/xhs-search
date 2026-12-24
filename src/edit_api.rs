//! 原地编辑（edit）核心：纯函数 payload 合并、参数校验与只读原稿拉取。

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::error::{ApiError, ErrorKind};
use crate::http::get_creator_api_typed;
use crate::session::Session;

pub const DETAIL_API: &str = "/web_api/sns/capa/postgw/note/detail";
pub const BUSINESS_BIND_API: &str = "/web_api/sns/capa/postgw/note/business_bind";
pub const UPDATE_API: &str = "/web_api/sns/capa/postgw/note/update";

const OWNERSHIP_ERR_MSG: &str = "无法读取本人可编辑原稿（仅支持修改当前登录账号本人的笔记）";

#[derive(Debug, Clone, Default)]
pub struct EditOptions {
    pub title: Option<String>,
    pub text: Option<String>,
    pub topics: Vec<String>,
    pub images: Vec<PathBuf>,
    /// Some(1)=私密(--private), Some(0)=公开(--public), None=不改。
    pub privacy: Option<u8>,
}

fn non_empty_trimmed(v: Option<&Value>) -> Option<String> {
    v.and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn check_title(title: &str) -> Result<(), String> {
    let n = title.trim().chars().count();
    if n == 0 {
        return Err("标题不能为空".to_string());
    }
    if n > 20 {
        return Err(format!("标题不能超过 20 个字（当前 {n} 字）"));
    }
    Ok(())
}

fn check_text(text: &str) -> Result<(), String> {
    let n = text.trim().chars().count();
    if n == 0 {
        return Err("正文不能为空（如需保留原正文请勿传 --text）".to_string());
    }
    if n > 1000 {
        return Err(format!("正文不能超过 1000 个字（当前 {n} 字）"));
    }
    Ok(())
}

pub fn validate_edit_opts(opts: &EditOptions) -> Result<(), String> {
    if let Some(t) = &opts.title {
        check_title(t)?;
    }
    if let Some(t) = &opts.text {
        check_text(t)?;
    }
    for img in &opts.images {
        if !img.is_file() {
            return Err(format!("图片路径不存在或不是文件: {}", img.display()));
        }
    }
    Ok(())
}

pub fn parse_note_id_arg(arg: &str) -> Result<String, String> {
    let s = arg.trim();
    if s.is_empty() {
        return Err("笔记链接或 note_id 不能为空".to_string());
    }
    if s.contains("xiaohongshu.com") || s.contains("http") {
        let note_ref = crate::api::parse_note_url(s);
        let id = note_ref.note_id.trim();
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) || id.chars().count() > 32 {
            return Err(format!("无法从链接中解析合法的 note_id: {arg}"));
        }
        return Ok(id.to_string());
    }
    if s.chars().count() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric()) {
        Ok(s.to_string())
    } else {
        Err(format!("非法 note_id（仅允许 1..=32 位 ASCII 字母数字）: {arg}"))
    }
}

fn extract_original_id(original: &Value) -> Option<String> {
    non_empty_trimmed(original.get("id"))
        .or_else(|| non_empty_trimmed(original.pointer("/common/note_id")))
        .or_else(|| non_empty_trimmed(original.pointer("/common/id")))
}

fn envelope_failed(env: &Value) -> bool {
    let code_ok = env.get("code").and_then(|c| c.as_i64()) == Some(0);
    let success_true = env.get("success").and_then(|s| s.as_bool()) == Some(true);
    !code_ok && !success_true
}

fn business_err(code: Option<i64>, detail: impl Into<String>) -> ApiError {
    ApiError {
        kind: ErrorKind::Business,
        code,
        message: format!("{OWNERSHIP_ERR_MSG}：{}", detail.into()),
        verify_type: None,
        verify_uuid: None,
    }
}

fn business_bind_err(env: &Value) -> ApiError {
    let code = env.get("code").and_then(|c| c.as_i64());
    let msg = env.get("msg").and_then(|m| m.as_str()).unwrap_or("business_bind 返回业务错误");
    ApiError {
        kind: ErrorKind::Business,
        code,
        message: format!("business_bind 拉取失败（拒绝丢弃原话题绑定）: {msg}"),
        verify_type: None,
        verify_uuid: None,
    }
}

pub async fn fetch_editable_note(session: &mut Session, note_id: &str) -> Result<(Value, Value), ApiError> {
    let detail = get_creator_api_typed(
        session,
        &format!("{DETAIL_API}?note_id={note_id}&source=web&edit_mode=1"),
    )
    .await?;
    if envelope_failed(&detail) {
        let code = detail.get("code").and_then(|c| c.as_i64());
        let msg = detail.get("msg").and_then(|m| m.as_str()).unwrap_or("detail 返回业务失败");
        return Err(business_err(code, msg.to_string()));
    }

    // 测试友好间隔：默认固定 1.5s；XHS_EDIT_STEP_DELAY_MS 仅供本地测试覆盖毫秒数（设 0 跳过等待）。
    let delay_ms = std::env::var("XHS_EDIT_STEP_DELAY_MS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(1500);
    tokio::time::sleep(Duration::from_millis(delay_ms)).await;

    let bind_env = get_creator_api_typed(session, &format!("{BUSINESS_BIND_API}?note_id={note_id}")).await?;

    // detail 归属硬校验（在返回 bind 错误前先做 detail 检查也可，但 bind 明确报错同样不能静默丢）
    let data = detail
        .get("data")
        .filter(|d| !d.is_null() && d.is_object())
        .cloned()
        .ok_or_else(|| business_err(detail.get("code").and_then(|c| c.as_i64()), "detail.data 缺失或为空"))?;
    let orig_id = extract_original_id(&data)
        .ok_or_else(|| business_err(detail.get("code").and_then(|c| c.as_i64()), "原稿缺少可校验的归属 ID"))?;
    if orig_id != note_id {
        return Err(business_err(
            detail.get("code").and_then(|c| c.as_i64()),
            format!("原稿归属 ID ({orig_id}) 与目标 note_id ({note_id}) 不一致"),
        ));
    }

    if envelope_failed(&bind_env) {
        return Err(business_bind_err(&bind_env));
    }
    let bind_data = match bind_env.get("data") {
        None | Some(Value::Null) => json!([]),
        Some(v) => v.clone(),
    };
    Ok((data, bind_data))
}

fn map_fallback_images(original: &Value) -> Vec<Value> {
    let src = original.get("images_list")
        .or_else(|| original.get("images"))
        .or_else(|| original.pointer("/common/images_list"))
        .or_else(|| original.pointer("/common/images"))
        .and_then(|v| v.as_array());
    let Some(arr) = src else { return Vec::new(); };
    arr.iter().map(|item| {
        let fid = item.get("file_id")
            .or_else(|| item.get("fileid"))
            .cloned()
            .unwrap_or(Value::String(String::new()));
        json!({
            "file_id": fid,
            "width": item.get("width").cloned().unwrap_or(json!(0)),
            "height": item.get("height").cloned().unwrap_or(json!(0)),
        })
    }).collect()
}

fn build_image_info(original: &Value, opts: &EditOptions, uploaded_images: Option<&[Value]>) -> Result<Value, String> {
    if !opts.images.is_empty() {
        if let Some(list) = uploaded_images {
            if list.is_empty() {
                return Err("替换图片列表为空，图文笔记至少保留一张图片".to_string());
            }
            return Ok(Value::Array(list.to_vec()));
        }
        let placeholders: Vec<Value> = opts.images.iter().map(|p| {
            json!({
                "local_path": p.to_string_lossy(),
                "file_id": "（--yes 执行时上传后填充）",
            })
        }).collect();
        return Ok(Value::Array(placeholders));
    }
    let preserved = match original.get("image_info") {
        Some(v) if v.is_array() => v.clone(),
        Some(v) if v.get("images").and_then(|i| i.as_array()).is_some() => v.get("images").unwrap().clone(),
        _ => Value::Array(map_fallback_images(original)),
    };
    if preserved.as_array().map(|a| a.is_empty()).unwrap_or(true) {
        return Err("image_info 为空，图文笔记必须至少包含一张图片".to_string());
    }
    Ok(preserved)
}

fn append_topic_tags(desc: &str, resolved: &[(String, String)], opts_topics: &[String]) -> String {
    let mut out = desc.to_string();
    let pairs: Vec<(&str, &str)> = if !resolved.is_empty() {
        resolved.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect()
    } else {
        // 编排层尚未解析 topic_id 时的兜底：按无 id 格式输出。
        opts_topics.iter().map(|name| ("", name.as_str())).collect()
    };
    for (tag_id, tag_name) in pairs {
        if tag_name.trim().is_empty() { continue; }
        let tag = if !tag_id.trim().is_empty() {
            format!("#{tag_name}[话题]#")
        } else {
            format!("#{tag_name}#")
        };
        if out.contains(&tag) {
            continue;
        }
        if out.trim().is_empty() {
            out = tag;
        } else if out.ends_with(char::is_whitespace) {
            out.push_str(&tag);
        } else {
            out.push(' ');
            out.push_str(&tag);
        }
    }
    out
}

fn merge_business_binds(binds: &Value, resolved: &[(String, String)], opts_topics: &[String]) -> String {
    let arr_opt: Option<Vec<Value>> = if let Some(a) = binds.as_array() {
        Some(a.clone())
    } else if let Some(a) = binds.get("binds").and_then(|v| v.as_array()) {
        Some(a.clone())
    } else if let Some(a) = binds.get("list").and_then(|v| v.as_array()) {
        Some(a.clone())
    } else if binds.is_null() {
        Some(Vec::new())
    } else {
        None
    };
    let Some(mut arr) = arr_opt else {
        return binds.to_string();
    };
    let pairs: Vec<(&str, &str)> = if !resolved.is_empty() {
        resolved.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect()
    } else {
        opts_topics.iter().map(|name| ("", name.as_str())).collect()
    };
    if !opts_topics.is_empty() {
        for (id, name) in pairs {
            if name.is_empty() { continue; }
            let exists = arr.iter().any(|item| {
                let id_match = !id.is_empty() && item.get("id").and_then(|v| v.as_str()) == Some(id);
                let name_match = item.get("name").and_then(|v| v.as_str()) == Some(name);
                id_match || name_match
            });
            if !exists {
                arr.push(json!({"id": id, "name": name, "type": "topic"}));
            }
        }
    }
    serde_json::to_string(&arr).unwrap_or_else(|_| "[]".to_string())
}

pub fn merge_edit_payload(
    target_note_id: &str,
    original: &Value,
    binds: &Value,
    opts: &EditOptions,
    resolved_topic_tags: &[(String, String)],
    uploaded_images: Option<&[Value]>,
) -> Result<Value, String> {
    // 归属 ID 防御：原稿里能提取到非空 ID 时必须与目标一致。
    if let Some(orig_id) = extract_original_id(original) {
        if orig_id != target_note_id {
            return Err(format!("原稿归属 ID ({orig_id}) 与目标 note_id ({target_note_id}) 不一致"));
        }
    }

    let common_src = original.get("common").filter(|c| c.is_object());
    let pick_str = |key: &str| -> Option<String> {
        common_src.and_then(|c| c.get(key)).and_then(|v| v.as_str()).map(str::to_string)
            .or_else(|| original.get(key).and_then(|v| v.as_str()).map(str::to_string))
    };

    let orig_title = pick_str("title").unwrap_or_default();
    let title = opts.title.clone().unwrap_or(orig_title);
    check_title(&title)?;

    let orig_desc = pick_str("desc").unwrap_or_default();
    let mut desc = match &opts.text {
        Some(t) => { check_text(t)?; t.clone() }
        None => orig_desc,
    };
    if !opts.topics.is_empty() {
        desc = append_topic_tags(&desc, resolved_topic_tags, &opts.topics);
    }
    check_text(&desc)?;

    let image_info = build_image_info(original, opts, uploaded_images)?;

    let mut common: Map<String, Value> = common_src
        .and_then(|c| c.as_object())
        .cloned()
        .unwrap_or_default();
    common.insert("note_id".to_string(), json!(target_note_id));
    common.insert("type".to_string(), json!(pick_str("type").unwrap_or_else(|| "normal".to_string())));
    common.insert("title".to_string(), json!(title));
    common.insert("desc".to_string(), json!(desc));

    // privacy_info：保留原字段，仅在显式指定时覆盖 op_type/type。
    let privacy_base = common.get("privacy_info").filter(|p| p.is_object()).cloned()
        .or_else(|| original.get("privacy_info").filter(|p| p.is_object()).cloned())
        .or_else(|| common.get("privacy").filter(|p| p.is_object()).cloned())
        .or_else(|| original.get("privacy").filter(|p| p.is_object()).cloned())
        .unwrap_or_else(|| json!({"type": 0, "op_type": 1}));
    let mut privacy_obj = privacy_base.as_object().cloned().unwrap_or_default();
    if let Some(t) = opts.privacy {
        privacy_obj.insert("op_type".to_string(), json!(1));
        privacy_obj.insert("type".to_string(), json!(t));
    }
    common.insert("privacy_info".to_string(), Value::Object(privacy_obj));

    let business_binds_str = merge_business_binds(binds, resolved_topic_tags, &opts.topics);
    common.insert("business_binds".to_string(), json!(business_binds_str));

    let mut out: Map<String, Value> = original.as_object().cloned().unwrap_or_default();
    out.insert("common".to_string(), Value::Object(common));
    out.insert("image_info".to_string(), image_info);
    out.insert("business_binds".to_string(), json!(business_binds_str));
    Ok(Value::Object(out))
}
