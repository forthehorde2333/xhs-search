//! 原地编辑（edit）核心：纯函数 payload 合并、参数校验与只读原稿拉取。

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::error::{ApiError, ErrorKind, exit_code_of};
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

fn truncate_200(s: &str) -> String {
    s.chars().take(200).collect()
}

fn business_bind_err_from_env(env: &Value) -> ApiError {
    let code = env.get("code").and_then(|c| c.as_i64());
    let msg = truncate_200(env.get("msg").and_then(|m| m.as_str()).unwrap_or("business_bind 返回业务错误"));
    ApiError {
        kind: ErrorKind::Business,
        code,
        message: format!("business_bind 拉取失败（拒绝丢弃原话题绑定）: {msg}"),
        verify_type: None,
        verify_uuid: None,
    }
}

fn wrap_bind_business_err(e: &ApiError) -> ApiError {
    ApiError {
        kind: ErrorKind::Business,
        code: e.code,
        message: format!("business_bind 拉取失败（拒绝丢弃原话题绑定）: {}", truncate_200(&e.message)),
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
        return Err(business_err(code, truncate_200(msg)));
    }

    // 归属硬校验前置：非本人笔记在 sleep 与第二次 GET 之前立即拒绝。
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

    // 测试友好间隔：默认固定 1.5s；XHS_EDIT_STEP_DELAY_MS 仅供本地测试覆盖毫秒数（设 0 跳过等待）。
    let delay_ms = std::env::var("XHS_EDIT_STEP_DELAY_MS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(1500);
    tokio::time::sleep(Duration::from_millis(delay_ms)).await;

    let bind_env = match get_creator_api_typed(session, &format!("{BUSINESS_BIND_API}?note_id={note_id}")).await {
        Ok(v) => v,
        Err(ref e) if exit_code_of(e) == 5 || exit_code_of(e) == 3 => return Err(e.clone()),
        Err(e) => return Err(wrap_bind_business_err(&e)),
    };

    if envelope_failed(&bind_env) {
        return Err(business_bind_err_from_env(&bind_env));
    }
    let bind_data = match bind_env.get("data") {
        None | Some(Value::Null) => json!([]),
        Some(v) => v.clone(),
    };
    Ok((data, bind_data))
}

fn normalize_image_item(item: &Value) -> Option<Value> {
    let obj = item.as_object()?;
    let fid = non_empty_trimmed(obj.get("file_id")).or_else(|| non_empty_trimmed(obj.get("fileid")))?;
    let mut out = obj.clone();
    out.remove("fileid");
    out.insert("file_id".to_string(), json!(fid));
    Some(Value::Object(out))
}

fn normalize_image_array(arr: &[Value]) -> Vec<Value> {
    arr.iter().filter_map(normalize_image_item).collect()
}

fn extract_original_images(original: &Value) -> Vec<Value> {
    let candidates = [
        original.get("image_info"),
        original.pointer("/common/image_info"),
        original.get("images_list"),
        original.get("images"),
        original.pointer("/common/images_list"),
        original.pointer("/common/images"),
    ];
    for cand in candidates.into_iter().flatten() {
        if let Some(arr) = cand.as_array() {
            return normalize_image_array(arr);
        }
        if let Some(inner) = cand.get("images").and_then(|v| v.as_array()) {
            return normalize_image_array(inner);
        }
    }
    Vec::new()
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
    let arr = extract_original_images(original);
    if arr.is_empty() {
        return Err("image_info 为空，图文笔记必须至少包含一张带 file_id 的图片".to_string());
    }
    Ok(Value::Array(arr))
}

fn append_topic_tags(desc: &str, resolved: &[(String, String)], opts_topics: &[String]) -> String {
    let mut out = desc.to_string();
    let pairs: Vec<(&str, &str)> = if !resolved.is_empty() {
        resolved.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect()
    } else {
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
    let mut arr: Vec<Value> = if let Some(a) = binds.as_array() {
        a.clone()
    } else if let Some(a) = binds.get("binds").and_then(|v| v.as_array()) {
        a.clone()
    } else if let Some(a) = binds.get("list").and_then(|v| v.as_array()) {
        a.clone()
    } else {
        Vec::new()
    };
    if !opts_topics.is_empty() {
        let pairs: Vec<(&str, &str)> = if !resolved.is_empty() {
            resolved.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect()
        } else {
            opts_topics.iter().map(|name| ("", name.as_str())).collect()
        };
        for (id, name) in pairs {
            if name.is_empty() { continue; }
            let exists = arr.iter().any(|item| {
                let id_match = !id.is_empty() && item.get("id").and_then(|v| v.as_str()) == Some(id);
                let name_match = item.get("name").and_then(|v| v.as_str()) == Some(name);
                id_match || name_match
            });
            if !exists {
                let mut obj = Map::new();
                if !id.is_empty() {
                    obj.insert("id".to_string(), json!(id));
                }
                obj.insert("name".to_string(), json!(name));
                obj.insert("type".to_string(), json!("topic"));
                arr.push(Value::Object(obj));
            }
        }
    }
    serde_json::to_string(&arr).unwrap_or_else(|_| "[]".to_string())
}

fn build_privacy_info(original: &Value, common_src: Option<&Map<String, Value>>, opts_privacy: Option<u8>) -> Value {
    let obj_from = |v: &Value| v.as_object().cloned();
    let base = common_src.and_then(|c| c.get("privacy_info")).and_then(obj_from)
        .or_else(|| original.get("privacy_info").and_then(obj_from))
        .or_else(|| common_src.and_then(|c| c.get("privacy")).and_then(obj_from))
        .or_else(|| original.get("privacy").and_then(obj_from));
    if let Some(mut obj) = base {
        if let Some(t) = opts_privacy {
            obj.insert("op_type".to_string(), json!(1));
            obj.insert("type".to_string(), json!(t));
        }
        return Value::Object(obj);
    }
    let numeric = common_src.and_then(|c| c.get("privacy")).and_then(|v| v.as_u64())
        .or_else(|| original.get("privacy").and_then(|v| v.as_u64()));
    if let Some(n) = numeric {
        let t = opts_privacy.unwrap_or(n as u8);
        return json!({"type": t, "op_type": 1});
    }
    if let Some(t) = opts_privacy {
        return json!({"type": t, "op_type": 1});
    }
    json!({"type": 0, "op_type": 1})
}

pub fn merge_edit_payload(
    target_note_id: &str,
    original: &Value,
    binds: &Value,
    opts: &EditOptions,
    resolved_topic_tags: &[(String, String)],
    uploaded_images: Option<&[Value]>,
) -> Result<Value, String> {
    if let Some(orig_id) = extract_original_id(original) {
        if orig_id != target_note_id {
            return Err(format!("原稿归属 ID ({orig_id}) 与目标 note_id ({target_note_id}) 不一致"));
        }
    }

    let common_src = original.get("common").and_then(|c| c.as_object());
    let is_flat = common_src.is_none();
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
    if opts.text.is_none() && opts.topics.is_empty() {
        if desc.chars().count() > 1000 {
            return Err(format!("正文不能超过 1000 个字（当前 {} 字）", desc.chars().count()));
        }
    } else {
        check_text(&desc)?;
    }

    let image_info = build_image_info(original, opts, uploaded_images)?;

    let mut common: Map<String, Value> = Map::new();
    if is_flat {
        const SKIP_FLAT: &[&str] = &[
            "note_id", "id", "type", "title", "desc", "privacy", "privacy_info",
            "business_binds", "image_info", "images", "images_list", "location", "at_user",
            "common", "url", "xsec_token", "xsec_source", "time", "last_update_time",
        ];
        if let Some(obj) = original.as_object() {
            for (k, v) in obj {
                if !SKIP_FLAT.contains(&k.as_str()) {
                    common.insert(k.clone(), v.clone());
                }
            }
        }
    }
    if let Some(cs) = common_src {
        common.extend(cs.iter().map(|(k, v)| (k.clone(), v.clone())));
    }

    common.insert("note_id".to_string(), json!(target_note_id));
    common.insert("type".to_string(), json!(pick_str("type").unwrap_or_else(|| "normal".to_string())));
    common.insert("title".to_string(), json!(title));
    common.insert("desc".to_string(), json!(desc));
    common.insert("privacy_info".to_string(), build_privacy_info(original, common_src, opts.privacy));
    common.remove("privacy");

    let business_binds_str = merge_business_binds(binds, resolved_topic_tags, &opts.topics);
    common.insert("business_binds".to_string(), json!(business_binds_str));

    let mut out: Map<String, Value> = Map::new();
    out.insert("common".to_string(), Value::Object(common));
    out.insert("image_info".to_string(), image_info);
    out.insert("business_binds".to_string(), json!(business_binds_str));
    if let Some(obj) = original.as_object() {
        for key in ["location", "at_user"] {
            if let Some(v) = obj.get(key) {
                out.insert(key.to_string(), v.clone());
            }
        }
    }
    Ok(Value::Object(out))
}
