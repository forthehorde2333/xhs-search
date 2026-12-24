//! 创作者平台图片上传（ROS/COS 签名）与图文发布数据构造。

use std::path::Path;

use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use crate::error::{ApiError, ErrorKind};

type HmacSha1 = Hmac<Sha1>;

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hmac_sha1_hex(key: &[u8], msg: &[u8]) -> String {
    let mut mac = HmacSha1::new_from_slice(key).expect("HMAC accepts any key length");
    Mac::update(&mut mac, msg);
    hex_lower(&mac.finalize().into_bytes())
}

pub fn ros_signature(message: &str, file_id: &str, content_length: u64, host: &str) -> String {
    let key_hex = hmac_sha1_hex(b"null", message.as_bytes());
    let new_message = format!("put\n/spectrum/{file_id}\n\ncontent-length={content_length}&host={host}\n");
    let mut hasher = Sha1::new();
    hasher.update(new_message.as_bytes());
    let params_hash = hex_lower(&hasher.finalize());
    let m2 = format!("sha1\n{message}\n{params_hash}\n");
    hmac_sha1_hex(key_hex.as_bytes(), m2.as_bytes())
}

pub fn ros_auth_header(message: &str, signature: &str) -> String {
    format!(
        "q-sign-algorithm=sha1&q-ak=null&q-sign-time={message}&q-key-time={message}&q-header-list=content-length;host&q-url-param-list=&q-signature={signature}"
    )
}

pub fn image_size(bytes: &[u8]) -> Option<(u32, u32, &'static str)> {
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((w, h, "image/png"));
    }
    if bytes.len() >= 10 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return Some((w, h, "image/gif"));
    }
    if bytes.len() > 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2usize;
        while i + 8 < bytes.len() {
            if bytes[i] != 0xFF { i += 1; continue; }
            let marker = bytes[i + 1];
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                i += 2;
                continue;
            }
            let seg_len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if (0xC0..=0xC3).contains(&marker) || (0xC5..=0xC7).contains(&marker) || (0xC9..=0xCB).contains(&marker) {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
                return Some((w, h, "image/jpeg"));
            }
            if seg_len < 2 { break; }
            i += 2 + seg_len;
        }
        return None;
    }
    if bytes.len() >= 30 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        if &bytes[12..16] == b"VP8X" {
            let w = (u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0])) + 1;
            let h = (u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0])) + 1;
            return Some((w, h, "image/webp"));
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermitInfo {
    pub upload_host: String,
    pub file_id: String,
    pub expire_time: String,
    pub token: String,
}

pub fn permit_first(v: &Value) -> Result<PermitInfo, String> {
    let arr = v
        .pointer("/data/uploadTempPermits")
        .and_then(|a| a.as_array())
        .or_else(|| v.pointer("/data/data/uploadTempPermits").and_then(|a| a.as_array()))
        .ok_or_else(|| "permit 响应缺少 uploadTempPermits 数组".to_string())?;
    let first = arr.first().ok_or_else(|| "permit 响应 uploadTempPermits 为空".to_string())?;
    let raw_host = first.get("uploadAddr").and_then(|s| s.as_str()).unwrap_or("ros-upload.xiaohongshu.com");
    let host_only = raw_host.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string();
    let full_ids = first.get("fileIds").and_then(|a| a.as_array()).and_then(|a| a.first()).and_then(|s| s.as_str()).unwrap_or("");
    let file_id = full_ids.rsplit('/').next().unwrap_or(full_ids).to_string();
    if file_id.is_empty() {
        return Err("permit 返回的 fileIds 为空".to_string());
    }
    let expire_time = match first.get("expireTime") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => return Err("permit 返回缺少 expireTime".to_string()),
    };
    let token = first.get("token").and_then(|s| s.as_str()).unwrap_or("").to_string();
    Ok(PermitInfo {
        upload_host: host_only,
        file_id,
        expire_time,
        token,
    })
}

fn business_err(msg: impl Into<String>) -> ApiError {
    ApiError {
        kind: ErrorKind::Business,
        code: None,
        message: msg.into(),
        verify_type: None,
        verify_uuid: None,
    }
}

fn env_override_url(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|s| s.trim_end_matches('/').to_string()).filter(|s| !s.is_empty())
}

pub async fn get_permit(session: &mut crate::session::Session) -> Result<PermitInfo, ApiError> {
    let api = "/api/media/v1/upload/creator/permit?biz_name=spectrum&scene=image&file_count=1&version=1&source=web";
    let url = crate::http::full_url(api);
    let overrides = crate::headers::SignOverrides::default();
    let (headers_raw, _) = crate::headers::signed_request_params(session, api, "", "GET", &overrides)
        .map_err(|e| business_err(format!("permit 签名失败：{e}")))?;
    let headers = with_creator_origin(headers_raw);
    let raw = crate::http::send_request(&session.client, "GET", &url, &headers, None, Some(std::time::Duration::from_secs(30)))
        .await
        .map_err(|e| business_err(format!("permit 请求失败：{e}")))?;
    let v = crate::error::classify_response(raw.status, &raw.body, &raw.headers)?;
    let mut info = permit_first(&v).map_err(|e| business_err(e))?;
    if let Some(ov) = env_override_url("XHS_ROS_BASE_URL_OVERRIDE") {
        // 测试模式：把上传地址重定向到本地 mock server
        let ov_host = ov.trim_start_matches("http://").trim_start_matches("https://");
        info.upload_host = ov_host.to_string();
    }
    Ok(info)
}

pub struct UploadedImage {
    pub file_id: String,
    pub width: u32,
    pub height: u32,
    pub mime: String,
    pub file_size: usize,
}

pub async fn upload_one_image(session: &mut crate::session::Session, path: &Path) -> Result<UploadedImage, ApiError> {
    // 先读本地文件与尺寸，路径错误时不浪费 permit 配额
    let bytes = std::fs::read(path).map_err(|e| business_err(format!("读取图片失败 {}: {e}", path.display())))?;
    let (width, height, mime) = image_size(&bytes).ok_or_else(|| business_err(format!("不支持的图片格式或无法解析宽高：{}", path.display())))?;
    let permit = get_permit(session).await?;

    // xt 与 expire_time 前 10 位秒数
    let now_sec = chrono::Utc::now().timestamp().to_string();
    let xt = if now_sec.len() > 10 { now_sec[..10].to_string() } else { now_sec };
    let exp = if permit.expire_time.len() >= 10 { permit.expire_time[..10].to_string() } else { permit.expire_time.clone() };
    let message = format!("{xt};{exp}");
    let sig = ros_signature(&message, &permit.file_id, bytes.len() as u64, &permit.upload_host);
    let auth = ros_auth_header(&message, &sig);

    let upload_origin = if env_override_url("XHS_ROS_BASE_URL_OVERRIDE").is_some() {
        format!("http://{}", permit.upload_host)
    } else {
        format!("https://{}", permit.upload_host)
    };
    let url = format!("{upload_origin}/spectrum/{}", permit.file_id);

    let req_headers = vec![
        ("accept".to_string(), "*/*".to_string()),
        ("authorization".to_string(), auth),
        ("x-cos-security-token".to_string(), permit.token.clone()),
        ("origin".to_string(), "https://creator.xiaohongshu.com".to_string()),
        ("referer".to_string(), "https://creator.xiaohongshu.com/".to_string()),
        ("user-agent".to_string(), session.user_agent.clone()),
    ];

    // 发原始二进制：send_request 只接受字符串 body，图片二进制可能非 UTF-8，直接用 wreq client 发
    let mut hmap = wreq::header::HeaderMap::new();
    let mut orig = wreq::header::OrigHeaderMap::new();
    for (k, v) in &req_headers {
        hmap.insert(wreq::header::HeaderName::from_bytes(k.as_bytes()).unwrap(), wreq::header::HeaderValue::from_str(v).unwrap());
        orig.insert(k.clone());
    }
    hmap.insert(wreq::header::HeaderName::from_static("content-length"), wreq::header::HeaderValue::from_str(&bytes.len().to_string()).unwrap());
    orig.insert("content-length".to_string());

    let resp = session.client
        .put(&url)
        .default_headers(false)
        .headers(hmap)
        .orig_headers(orig)
        .body(bytes.clone())
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| business_err(format!("图片上传请求失败：{e}")))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(business_err(format!("图片上传被拒绝（HTTP {status}）")));
    }

    Ok(UploadedImage {
        file_id: permit.file_id,
        width,
        height,
        mime: mime.to_string(),
        file_size: bytes.len(),
    })
}
pub fn creator_rap_fingerprint() -> Vec<u8> {
    let hex = include_str!("../assets/creator_rap_436.hex").trim();
    let mut out = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    let val = |b: u8| -> u8 {
        match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => 0,
        }
    };
    let mut i = 0;
    while i + 1 < bytes.len() {
        out.push((val(bytes[i]) << 4) | val(bytes[i + 1]));
        i += 2;
    }
    out
}

/// 组装小红书创作者图文发布 body（privacy_type: 0=公开, 1=仅自己可见）。
pub fn build_post_payload(
    title: &str,
    desc: &str,
    images: &[(String, u32, u32, String, usize)],
    privacy_type: u8,
    location: Option<Value>,
) -> Value {
    let business_binds = "{\"version\":1,\"noteId\":0,\"bizType\":0,\"noteOrderBind\":{},\"notePostTiming\":{},\"noteCollectionBind\":{\"id\":\"\"},\"noteSketchCollectionBind\":{\"id\":\"\"},\"noteCopyBind\":{\"copyable\":false},\"interactionPermissionBind\":{\"commentPermission\":0},\"optionRelationList\":[]}";
    let source = "{\"type\":\"web\",\"ids\":\"\",\"extraInfo\":\"{\\\"subType\\\":\\\"official\\\",\\\"systemId\\\":\\\"web\\\"}\"}";
    let context_json = "{\"recommend_title\":{\"recommend_title_id\":\"\",\"is_use\":3,\"used_index\":-1},\"recommendTitle\":[],\"recommend_topics\":{\"used\":[]}}";

    let img_items: Vec<Value> = images.iter().map(|(fid, w, h, mime, fsize)| {
        let extra = json!({
            "mimeType": mime,
            "image_metadata": { "bg_color": "", "origin_size": (*fsize as f64) / 1024.0 }
        });
        let extra_str = serde_json::to_string(&extra).unwrap_or_default();
        json!({
            "file_id": format!("spectrum/{fid}"),
            "width": w,
            "height": h,
            "metadata": { "source": -1 },
            "extra_info_json": extra_str
        })
    }).collect();

    json!({
        "common": {
            "type": "normal",
            "title": title,
            "note_id": "",
            "desc": desc,
            "source": source,
            "business_binds": business_binds,
            "ats": [],
            "hash_tag": [],
            "post_loc": location.unwrap_or_else(|| json!({})),
            "privacy_info": {
                "op_type": 1,
                "type": privacy_type,
                "user_ids": []
            },
            "goods_info": {},
            "biz_relations": [],
            "capa_trace_info": { "contextJson": context_json }
        },
        "image_info": { "images": img_items },
        "video_info": null
    })
}

pub async fn search_topic_name(session: &mut crate::session::Session, keyword: &str) -> Result<Option<(String, String)>, ApiError> {
    let api = "/web_api/sns/v1/search/topic";
    let body = json!({
        "keyword": keyword,
        "suggest_topic_request": { "title": "", "desc": format!("#{keyword}") },
        "page": { "page_size": 20, "page": 1 }
    });
    let v = post_creator_api(session, api, &body.to_string()).await?;
    let arr = v.pointer("/data/result").and_then(|a| a.as_array())
        .or_else(|| v.pointer("/data/topics").and_then(|a| a.as_array()));
    if let Some(first) = arr.and_then(|a| a.first()) {
        let id = first.get("id").or_else(|| first.get("topic_id")).and_then(|x| match x {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        });
        let name = first.get("name").or_else(|| first.get("topic_name")).and_then(|s| s.as_str()).unwrap_or(keyword).to_string();
        if let Some(id) = id.filter(|s| !s.is_empty()) {
            return Ok(Some((id, name)));
        }
    }
    Ok(None)
}

pub async fn post_note_typed(
    session: &mut crate::session::Session,
    payload: &Value,
) -> Result<Value, ApiError> {
    use crate::sign::rap::{RapRng, build_rap};
    let api = "/web_api/sns/v2/note";
    let data = serde_json::to_string(payload).unwrap_or_default();
    let mut rng = RapRng::new();
    let x_rap = build_rap(api, &data, &creator_rap_fingerprint(), &mut rng);
    let overrides = crate::headers::SignOverrides {
        ..crate::headers::SignOverrides::default()
    };
    let (headers_raw, body) = crate::headers::signed_request_params(session, api, &data, "POST", &overrides)
        .map_err(|e| business_err(format!("发布签名失败：{e}")))?;
    let mut headers = with_creator_origin(headers_raw);
    let insert_pos = headers.iter().position(|(k, _)| k == "x-s-common").map(|i| i + 1).unwrap_or(headers.len());
    headers.insert(insert_pos, ("x-rap-param".to_string(), x_rap));
    let url = crate::http::full_url(api);
    let raw = crate::http::send_request(&session.client, "POST", &url, &headers, Some(body.as_str()), Some(std::time::Duration::from_secs(30)))
        .await
        .map_err(|e| business_err(format!("发布请求失败：{e}")))?;
    let host = crate::headers::host_of(&url);
    crate::session::merge_response_cookies(session, &raw.set_cookies, &host);
    crate::error::classify_response(raw.status, &raw.body, &raw.headers)
}

/// 发送带创作者 Referer/Origin 的 POST 请求并合并 Set-Cookie。
pub async fn post_creator_api(
    session: &mut crate::session::Session,
    api: &str,
    data_json: &str,
) -> Result<Value, ApiError> {
    let overrides = crate::headers::SignOverrides::default();
    let (headers_raw, body) = crate::headers::signed_request_params(session, api, data_json, "POST", &overrides)
        .map_err(|e| business_err(e))?;
    let headers = with_creator_origin(headers_raw);
    let url = crate::http::full_url(api);
    let raw = crate::http::send_request(&session.client, "POST", &url, &headers, Some(body.as_str()), Some(std::time::Duration::from_secs(30)))
        .await
        .map_err(|e| business_err(e))?;
    let host = crate::headers::host_of(&url);
    crate::session::merge_response_cookies(session, &raw.set_cookies, &host);
    crate::error::classify_response(raw.status, &raw.body, &raw.headers)
}

/// 导流内容提醒：只警告不阻断（检测微信号/V信/11位手机号/二维码/群聊等常见特征）。
pub fn risk_warning(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let kws = ["微信", "vx", "wxid", "加v", "二维码", "扫码", "群聊", "加群", "公众号"];
    for kw in kws {
        if lower.contains(kw) {
            return Some(format!("内容包含疑似站外导流特征（{kw}），平台社区规范对此限流/折叠风险较高"));
        }
    }
    let digits: String = lower.chars().map(|ch| if ch.is_ascii_digit() { ch } else { ' ' }).collect();
    for token in digits.split_whitespace() {
        if token.len() == 11 && token.starts_with('1') {
            return Some("内容包含 11 位手机号，疑似站外联系方式，存在限流或处罚风险".to_string());
        }
    }
    None
}

pub fn with_creator_origin(headers: Vec<(String, String)>) -> Vec<(String, String)> {
    headers
        .into_iter()
        .map(|(k, v)| match k.as_str() {
            "origin" => ("origin".to_string(), "https://creator.xiaohongshu.com".to_string()),
            "referer" => ("referer".to_string(), "https://creator.xiaohongshu.com/".to_string()),
            other => (other.to_string(), v),
        })
        .collect()
}
