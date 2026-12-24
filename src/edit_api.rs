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

    // 测试友好间隔：默认随机 1.5–2.5s；XHS_EDIT_STEP_DELAY_MS 仅供本地测试覆盖毫秒数（设 0 跳过等待）。
    let delay_ms = std::env::var("XHS_EDIT_STEP_DELAY_MS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or_else(|| rand::random_range(1500..=2500u64));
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
                return Err("PARAM:替换图片列表为空，图文笔记至少保留一张图片".to_string());
            }
            return Ok(Value::Array(list.to_vec()));
        }
        let placeholders: Vec<Value> = opts.images.iter().map(|p| {
            let (w, h) = std::fs::read(p)
                .ok()
                .and_then(|b| crate::creator::image_size(&b))
                .map(|(w, h, _)| (w, h))
                .unwrap_or((0, 0));
            json!({
                "local_path": p.to_string_lossy(),
                "width": w,
                "height": h,
                "file_id": "（--yes 执行时上传后填充）",
            })
        }).collect();
        return Ok(Value::Array(placeholders));
    }
    let arr = extract_original_images(original);
    if arr.is_empty() {
        return Err("PARAM:image_info 为空，图文笔记必须至少包含一张带 file_id 的图片".to_string());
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
    check_title(&title).map_err(|e| format!("PARAM:{e}"))?;

    let orig_desc = pick_str("desc").unwrap_or_default();
    let mut desc = match &opts.text {
        Some(t) => { check_text(t).map_err(|e| format!("PARAM:{e}"))?; t.clone() }
        None => orig_desc,
    };
    if !opts.topics.is_empty() {
        desc = append_topic_tags(&desc, resolved_topic_tags, &opts.topics);
    }
    if opts.text.is_none() && opts.topics.is_empty() {
        if desc.chars().count() > 1000 {
            return Err(format!("PARAM:正文不能超过 1000 个字（当前 {} 字）", desc.chars().count()));
        }
    } else {
        check_text(&desc).map_err(|e| format!("PARAM:{e}"))?;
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


// ---- Task 6: CLI 编排（cmd_edit / cmd_edit_status） ----

use crate::creator::{risk_warning, search_topic_name, upload_one_image};
use crate::http::put_api_typed;
use crate::session::{bootstrap_typed, build_session};

fn step_delay() -> Duration {
    let ms = std::env::var("XHS_EDIT_STEP_DELAY_MS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or_else(|| rand::random_range(1500..=2500u64));
    Duration::from_millis(ms)
}

fn edit_out_json(v: &Value) {
    match serde_json::to_string(v) {
        Ok(s) => println!("{s}"),
        Err(e) => println!("{{\"ok\":false,\"action\":\"edit\",\"msg\":\"JSON 序列化失败: {e}\"}}"),
    }
}

/// 区分参数类错误（PARAM: 前缀 → 退出码 2）与运行期合并错误（→ 退出码 1）。
fn split_param_err(msg: &str) -> (i32, &str) {
    match msg.strip_prefix("PARAM:") {
        Some(rest) => (2, rest),
        None => (1, msg),
    }
}

fn edit_fail(action: &str, note_id: &str, code: i32, msg: impl Into<String>) -> i32 {
    edit_out_json(&json!({
        "ok": false,
        "action": action,
        "note_id": note_id,
        "code": code,
        "msg": msg.into(),
    }));
    code
}

fn edit_api_err(action: &str, note_id: &str, e: &ApiError) -> i32 {
    let code = exit_code_of(e);
    let mut v = json!({
        "ok": false,
        "action": action,
        "note_id": note_id,
        "code": code,
        "msg": e.message,
    });
    if let Some(vt) = &e.verify_type {
        v["verify_type"] = json!(vt);
    }
    if let Some(vu) = &e.verify_uuid {
        v["verify_uuid"] = json!(vu);
    }
    edit_out_json(&v);
    code
}

fn orig_str(orig: &Value, key: &str) -> String {
    orig.pointer(&format!("/common/{key}"))
        .and_then(|v| v.as_str())
        .or_else(|| orig.get(key).and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string()
}

fn orig_privacy(orig: &Value) -> u8 {
    orig.pointer("/common/privacy_info/type")
        .or_else(|| orig.pointer("/privacy_info/type"))
        .and_then(|v| v.as_u64())
        .map(|n| n as u8)
        .unwrap_or(0)
}

fn orig_images(orig: &Value) -> Vec<Value> {
    for cand in [
        orig.get("image_info"),
        orig.pointer("/common/image_info"),
        orig.get("images_list"),
        orig.get("images"),
    ].into_iter().flatten() {
        if let Some(arr) = cand.as_array() {
            return arr.clone();
        }
        if let Some(arr) = cand.get("images").and_then(|v| v.as_array()) {
            return arr.clone();
        }
    }
    Vec::new()
}

fn readback_summary_of(orig: &Value) -> Value {
    let desc: String = orig_str(orig, "desc").chars().take(80).collect();
    json!({
        "title": orig_str(orig, "title"),
        "desc_excerpt": desc,
        "image_count": orig_images(orig).len(),
        "privacy_type": orig_privacy(orig),
    })
}

async fn resolve_edit_topics(session: &mut Session, topics: &[String], warnings: &mut Vec<String>) -> Result<Vec<(String, String)>, ApiError> {
    let mut out = Vec::with_capacity(topics.len());
    for kw in topics {
        match search_topic_name(session, kw).await {
            Ok(Some((id, name))) => {
                out.push((id, if name.is_empty() { kw.clone() } else { name }));
            }
            Ok(None) => {
                warnings.push(format!("话题「{kw}」未解析到平台话题 ID，降级为普通文本标签 #{kw}#"));
                out.push((String::new(), kw.clone()));
            }
            Err(e) => {
                let code = exit_code_of(&e);
                if code == 5 || code == 3 {
                    return Err(e);
                }
                warnings.push(format!("话题「{kw}」解析失败（{}），降级为普通文本标签 #{kw}#", e.message));
                out.push((String::new(), kw.clone()));
            }
        }
    }
    Ok(out)
}

pub async fn cmd_edit(env: Option<&str>, note_arg: &str, opts: EditOptions, yes: bool, json: bool) -> i32 {
    let _ = json; // 无论是否 --json，统一向 stdout 输出单行 JSON 便于脚本解析
    let action = "edit";
    let note_id = match parse_note_id_arg(note_arg) {
        Ok(id) => id,
        Err(msg) => return edit_fail(action, note_arg, 2, msg),
    };
    if opts.title.is_none() && opts.text.is_none() && opts.topics.is_empty() && opts.images.is_empty() && opts.privacy.is_none() {
        return edit_fail(action, &note_id, 2, "至少需要传入一个修改项（--title / --text / --topic / --img / --private / --public）");
    }
    if let Err(msg) = validate_edit_opts(&opts) {
        return edit_fail(action, &note_id, 2, msg);
    }

    let mut session = match build_session(env) {
        Ok(s) => s,
        Err(msg) => return edit_fail(action, &note_id, 1, msg),
    };
    if let Err(e) = bootstrap_typed(&mut session).await {
        return edit_api_err(action, &note_id, &e);
    }

    if !yes {
        // dry-run：只读原稿，绝不 permit、上传或 PUT
        let (orig, binds) = match fetch_editable_note(&mut session, &note_id).await {
            Ok(v) => v,
            Err(e) => return edit_api_err(action, &note_id, &e),
        };
        let mut warnings = Vec::new();
        let resolved_tags = if opts.topics.is_empty() {
            Vec::new()
        } else {
            match resolve_edit_topics(&mut session, &opts.topics, &mut warnings).await {
                Ok(t) => t,
                Err(e) => return edit_api_err(action, &note_id, &e),
            }
        };
        let payload = match merge_edit_payload(&note_id, &orig, &binds, &opts, &resolved_tags, None) {
            Ok(p) => p,
            Err(msg) => {
                let (code, text) = split_param_err(&msg);
                return edit_fail(action, &note_id, code, text);
            }
        };

        let mut changes: Vec<&str> = Vec::new();
        if opts.title.is_some() { changes.push("title"); }
        if opts.text.is_some() { changes.push("desc"); }
        if !opts.topics.is_empty() { changes.push("topics"); }
        if !opts.images.is_empty() { changes.push("image_info"); }
        if opts.privacy.is_some() { changes.push("privacy_type"); }

        let new_desc_for_risk = payload.pointer("/common/desc").and_then(|v| v.as_str()).unwrap_or("");
        let warn = risk_warning(new_desc_for_risk).or_else(|| risk_warning(&orig_str(&orig, "title")));
        let before_desc: String = orig_str(&orig, "desc").chars().take(80).collect();

        edit_out_json(&json!({
            "ok": true,
            "dry_run": true,
            "action": "edit",
            "note_id": note_id,
            "method": "PUT",
            "endpoint": UPDATE_API,
            "changes": changes,
            "before": {
                "title": orig_str(&orig, "title"),
                "desc_excerpt": before_desc,
                "image_count": orig_images(&orig).len(),
                "privacy_type": orig_privacy(&orig),
            },
            "after_preview": payload,
            "warning": warn,
            "warnings": warnings,
            "msg": "仅拉取了本人原稿用于预览，未上传图片、未修改笔记；确认无误后加 --yes 实发",
        }));
        return 0;
    }

    // --yes 严格顺序
    // 步 1：bootstrap 已完成（user/me 验登录并拿到 user_id），步间延时
    tokio::time::sleep(step_delay()).await;

    // 步 2：重新拉最新本人原稿和 binds
    let (orig, binds) = match fetch_editable_note(&mut session, &note_id).await {
        Ok(v) => v,
        Err(e) => return edit_api_err(action, &note_id, &e),
    };
    tokio::time::sleep(step_delay()).await;

    // 步 3：话题解析 + 仅当传了 --img 时逐张上传，任一失败立即退出绝不 PUT
    let mut warnings = Vec::new();
    let resolved_tags = if opts.topics.is_empty() {
        Vec::new()
    } else {
        match resolve_edit_topics(&mut session, &opts.topics, &mut warnings).await {
            Ok(t) => t,
            Err(e) => return edit_api_err(action, &note_id, &e),
        }
    };
    let mut uploaded_images: Vec<Value> = Vec::new();
    if !opts.images.is_empty() {
        for (idx, path) in opts.images.iter().enumerate() {
            if idx > 0 {
                tokio::time::sleep(step_delay()).await;
            }
            match upload_one_image(&mut session, path).await {
                Ok(u) => {
                    uploaded_images.push(json!({"file_id": u.file_id, "width": u.width, "height": u.height}));
                }
                Err(e) => {
                    return edit_api_err(action, &note_id, &e);
                }
            }
        }
    }
    tokio::time::sleep(step_delay()).await;

    // 步 4：本地合并并硬校验，失败绝不 PUT
    let uploaded_opt = if opts.images.is_empty() { None } else { Some(uploaded_images.as_slice()) };
    let payload = match merge_edit_payload(&note_id, &orig, &binds, &opts, &resolved_tags, uploaded_opt) {
        Ok(p) => p,
        Err(msg) => {
            let (code, text) = split_param_err(&msg);
            return edit_fail(action, &note_id, code, text);
        }
    };
    let title_ok = payload.pointer("/common/title").and_then(|v| v.as_str())
        .map(|t| { let n = t.trim().chars().count(); n > 0 && n <= 20 })
        .unwrap_or(false);
    let desc_ok = payload.pointer("/common/desc").and_then(|v| v.as_str())
        .map(|d| d.chars().count() <= 1000)
        .unwrap_or(false);
    let note_ok = payload.pointer("/common/note_id").and_then(|v| v.as_str()) == Some(note_id.as_str());
    let imgs_ok = payload.get("image_info").and_then(|v| v.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
    if !(note_ok && title_ok && desc_ok && imgs_ok) {
        return edit_fail(action, &note_id, 1, "合并后的编辑 payload 未通过本地硬校验（note_id/title/desc/image_info），拒绝发送 PUT");
    }

    // 步 5：PUT 恰一次，绝不自动重发
    let put_body = payload.to_string();
    let sub_title = payload.pointer("/common/title").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let sub_desc = payload.pointer("/common/desc").and_then(|v| v.as_str()).unwrap_or("").to_string();
    match put_api_typed(&mut session, UPDATE_API, &put_body).await {
        Ok(v) => {
            let success = v.get("success").and_then(|b| b.as_bool()) == Some(true)
                || v.get("code").and_then(|c| c.as_i64()) == Some(0);
            if !success {
                let msg = v.get("msg").and_then(|m| m.as_str()).unwrap_or("平台返回业务失败").to_string();
                let code = v.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
                edit_out_json(&json!({
                    "ok": false,
                    "action": action,
                    "note_id": note_id,
                    "code": code,
                    "msg": msg,
                    "result": v,
                }));
                return 1;
            }

            let wait = if std::env::var("XHS_EDIT_STEP_DELAY_MS").is_ok() {
                step_delay()
            } else {
                Duration::from_millis(2000).max(step_delay())
            };
            tokio::time::sleep(wait).await;
            let readback = get_creator_api_typed(&mut session, &format!("{DETAIL_API}?note_id={note_id}&source=web&edit_mode=1")).await;
            let (verified, summary) = match readback {
                Ok(rb) => {
                    let rob = rb.get("data").filter(|d| d.is_object()).unwrap_or(&rb);
                    let rb_title = orig_str(rob, "title").trim().to_string();
                    let rb_desc = orig_str(rob, "desc");
                    let title_match = rb_title == sub_title;
                    let desc_match = rb_desc.trim() == sub_desc.trim();
                    (title_match && desc_match, readback_summary_of(rob))
                }
                Err(_) => (false, Value::Null),
            };
            let msg = if verified {
                "笔记已原地更新并回读确认"
            } else {
                "平台编辑已提交，可能仍在审核刷新中，请勿重复提交"
            };
            let mut out = json!({
                "ok": true,
                "action": "edit",
                "note_id": note_id,
                "verified": verified,
                "result": v,
                "readback_summary": summary,
                "msg": msg,
            });
            if !warnings.is_empty() {
                out["warnings"] = json!(warnings);
            }
            edit_out_json(&out);
            0
        }
        Err(e) => {
            if e.message.starts_with("UNCERTAIN_PUT:") || (e.kind == ErrorKind::Business && e.message.starts_with("HTTP 5")) {
                edit_out_json(&json!({
                    "ok": false,
                    "action": action,
                    "note_id": note_id,
                    "uncertain": true,
                    "msg": "编辑请求已发出但响应不确定（网络中断/非JSON响应/网关5xx），平台可能已生效。请勿直接重跑 edit，请先用只读命令核对：xhs-cli edit-status <note_id>",
                    "detail": e.message,
                }));
                1
            } else {
                edit_api_err(action, &note_id, &e)
            }
        }
    }
}

pub async fn cmd_edit_status(env: Option<&str>, note_arg: &str, json: bool) -> i32 {
    let _ = json;
    let action = "edit-status";
    let note_id = match parse_note_id_arg(note_arg) {
        Ok(id) => id,
        Err(msg) => return edit_fail(action, note_arg, 2, msg),
    };
    let mut session = match build_session(env) {
        Ok(s) => s,
        Err(msg) => return edit_fail(action, &note_id, 1, msg),
    };
    if let Err(e) = bootstrap_typed(&mut session).await {
        return edit_api_err(action, &note_id, &e);
    }
    let (orig, _) = match fetch_editable_note(&mut session, &note_id).await {
        Ok(v) => v,
        Err(e) => return edit_api_err(action, &note_id, &e),
    };
    let desc_full = orig_str(&orig, "desc");
    let desc_excerpt: String = desc_full.chars().take(80).collect();
    let updated_at = orig.get("last_update_time").or_else(|| orig.get("time"))
        .or_else(|| orig.pointer("/common/last_update_time"))
        .or_else(|| orig.pointer("/common/time"))
        .cloned()
        .unwrap_or(Value::Null);
    edit_out_json(&json!({
        "ok": true,
        "action": "edit-status",
        "note_id": note_id,
        "title": orig_str(&orig, "title"),
        "desc_excerpt": desc_excerpt,
        "image_count": orig_images(&orig).len(),
        "privacy_type": orig_privacy(&orig),
        "updated_at": updated_at,
    }));
    0
}

