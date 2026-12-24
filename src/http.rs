//! wreq HTTP 客户端与 JSON 请求封装。

use std::future::Future;
use std::time::Duration;

use crate::headers::{SignOverrides, base_origin, host_of, signed_request_params};
use crate::session::{Session, merge_response_cookies};

/// 业务请求默认超时。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// 原始响应。
#[derive(Debug, Clone)]
pub struct RawResponse {
    pub status: u16,
    pub body: String,
    pub set_cookies: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
}

/// 构造 wreq 客户端：Chrome149 模拟 + 30s 超时。
pub fn build_client() -> Result<wreq::Client, String> {
    wreq::Client::builder()
        .emulation(wreq_util::Emulation::Chrome149)
        .timeout(DEFAULT_TIMEOUT)
        .build()
        .map_err(|e| format!("wreq client 构造失败: {e}"))
}

/// 构造不跟随重定向的客户端（登录导航请求 `allow_redirects=False` 使用）。
pub fn build_client_no_redirect() -> Result<wreq::Client, String> {
    wreq::Client::builder()
        .emulation(wreq_util::Emulation::Chrome149)
        .timeout(DEFAULT_TIMEOUT)
        .redirect(wreq::redirect::Policy::none())
        .build()
        .map_err(|e| format!("wreq client 构造失败: {e}"))
}

/// 脱敏 URL：保留 scheme://host/path，query 的每个值替换为 `***`，去掉 fragment。
/// 用于错误消息，避免把 `code` / `phone` / `xsec_token` 等敏感参数写进日志或 stdout。
pub fn redact_url(url: &str) -> String {
    let no_frag = url.split('#').next().unwrap_or(url);
    match no_frag.split_once('?') {
        Some((base, query)) => {
            let pairs: Vec<String> = query
                .split('&')
                .filter(|kv| !kv.is_empty())
                .map(|kv| {
                    let key = kv.split('=').next().unwrap_or("");
                    format!("{key}=***")
                })
                .collect();
            if pairs.is_empty() {
                base.to_string()
            } else {
                format!("{base}?{}", pairs.join("&"))
            }
        }
        None => no_frag.to_string(),
    }
}

/// 把错误文本里出现的完整 URL 替换成脱敏 URL（wreq 的 Display 会附带 `for uri (...)`）。
fn scrub_url(text: &str, url: &str, safe: &str) -> String {
    text.replace(url, safe)
}

/// 解析 Set-Cookie 响应头为 (name, value) 列表。
pub fn parse_set_cookies(values: &[&str]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for v in values {
        let first = v.split(';').next().unwrap_or("").trim();
        if let Some((name, value)) = first.split_once('=') {
            let name = name.trim();
            if !name.is_empty() {
                out.push((name.to_string(), value.trim().to_string()));
            }
        }
    }
    out
}

/// 发一次 HTTP 请求；headers 顺序按传入顺序写入 wire。
pub async fn send_request(
    client: &wreq::Client,
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&str>,
    timeout: Option<Duration>,
) -> Result<RawResponse, String> {
    let safe_url = redact_url(url);
    let m = wreq::Method::from_bytes(method.as_bytes())
        .map_err(|e| format!("非法 HTTP 方法 {method}: {e}"))?;
    let mut hmap = wreq::header::HeaderMap::new();
    let mut orig = wreq::header::OrigHeaderMap::new();
    for (k, v) in headers {
        let name = wreq::header::HeaderName::from_bytes(k.as_bytes())
            .map_err(|e| format!("非法请求头名 {k}: {e}"))?;
        let val = wreq::header::HeaderValue::from_str(v)
            .map_err(|e| format!("非法请求头值 {k}: {e}"))?;
        hmap.append(name, val);
        orig.insert(k.clone());
    }
    let mut rb = client
        .request(m, url)
        .default_headers(false)
        .headers(hmap)
        .orig_headers(orig);
    if let Some(t) = timeout {
        rb = rb.timeout(t);
    }
    if let Some(b) = body {
        rb = rb.body(b.to_string());
    }
    let resp = rb
        .send()
        .await
        .map_err(|e| {
            let detail = scrub_url(&e.to_string(), url, &safe_url);
            format!("请求失败 {method} {safe_url}: {detail}")
        })?;
    let status = resp.status().as_u16();
    let all_headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_ascii_lowercase(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let set_cookie_vals: Vec<String> = resp
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok().map(|s| s.to_string()))
        .collect();
    // wreq 已启用 gzip/deflate/br/zstd 解压 feature，响应体由 wreq 自动解码；
    // 若仍带 content-encoding，说明压缩格式未在 feature 中启用，明确报错。
    let remaining_encoding = resp
        .headers()
        .get("content-encoding")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "identity");
    if let Some(enc) = remaining_encoding {
        return Err(format!(
            "响应仍为压缩编码 {enc}（wreq 解压 feature 未覆盖），{method} {safe_url}"
        ));
    }
    let raw = resp
        .bytes()
        .await
        .map_err(|e| {
            let detail = scrub_url(&e.to_string(), url, &safe_url);
            format!("读取响应失败 {method} {safe_url}: {detail}")
        })?;
    let body = String::from_utf8_lossy(&raw).into_owned();
    let refs: Vec<&str> = set_cookie_vals.iter().map(|s| s.as_str()).collect();
    let set_cookies = parse_set_cookies(&refs);
    Ok(RawResponse {
        status,
        body,
        set_cookies,
        headers: all_headers,
    })
}

pub fn full_url(api: &str) -> String {
    if let Ok(ov) = std::env::var("XHS_EDITH_BASE_URL_OVERRIDE") {
        if !ov.trim().is_empty() && api.starts_with('/') {
            return format!("{}{}", ov.trim_end_matches('/'), api);
        }
    }
    if api.starts_with("http://") || api.starts_with("https://") {
        api.to_string()
    } else {
        format!("{}{}", base_origin(api), api)
    }
}

fn parse_json_body(status: u16, body: &str, url: &str) -> Result<serde_json::Value, String> {
    let safe_url = redact_url(url);
    if status < 200 || status >= 300 {
        let snippet: String = body.chars().take(200).collect();
        return Err(format!("HTTP {status} {safe_url}: {snippet}"));
    }
    serde_json::from_str(body).map_err(|e| {
        let snippet: String = body.chars().take(200).collect();
        format!("JSON 解析失败 {safe_url}: {e}; body={snippet}")
    })
}

/// 发送签名请求并返回 JSON（异步）。
pub async fn request_json_async(
    session: &mut Session,
    api: &str,
    data: &str,
    method: &str,
) -> Result<serde_json::Value, String> {
    let overrides = SignOverrides::default();
    let (headers, body) = signed_request_params(session, api, data, method, &overrides)?;
    let url = full_url(api);
    let client = session.client.clone();
    let host = host_of(&url);
    let body_opt = if method.eq_ignore_ascii_case("GET") {
        None
    } else {
        Some(body.as_str())
    };
    let raw = send_request(&client, method, &url, &headers, body_opt, None).await?;
    if !raw.set_cookies.is_empty() {
        merge_response_cookies(session, &raw.set_cookies, &host);
    }
    parse_json_body(raw.status, &raw.body, &url)
}

/// 发送带签名的 POST 请求并保留 ApiError 类型（写操作专用：单次请求，绝不重试）。
pub async fn post_api_typed(
    session: &mut Session,
    api: &str,
    data_json: &str,
) -> Result<serde_json::Value, crate::error::ApiError> {
    let overrides = SignOverrides::default();
    let (mut headers, body) = signed_request_params(session, api, data_json, "POST", &overrides).map_err(|e| {
        crate::error::ApiError {
            kind: crate::error::ErrorKind::Business,
            code: None,
            message: e,
            verify_type: None,
            verify_uuid: None,
        }
    })?;
    if api.contains("/api/redcaptcha/") {
        if let Some(h) = headers.iter_mut().find(|(k, _)| k == "referer") {
            h.1 = "https://www.xiaohongshu.com/login".to_string();
        } else {
            headers.push(("referer".to_string(), "https://www.xiaohongshu.com/login".to_string()));
        }
    }
    let url = full_url(api);
    let client = session.client.clone();
    let host = host_of(&url);
    let raw = send_request(&client, "POST", &url, &headers, Some(body.as_str()), None)
        .await
        .map_err(|e| crate::error::ApiError {
            kind: crate::error::ErrorKind::Business,
            code: None,
            message: e,
            verify_type: None,
            verify_uuid: None,
        })?;
    if !raw.set_cookies.is_empty() {
        merge_response_cookies(session, &raw.set_cookies, &host);
    }
    crate::error::classify_response(raw.status, &raw.body, &raw.headers)
}

/// creator 接口目标 URL：capa 路径默认走 creator.xiaohongshu.com；设了 override 则交给 full_url 重定向。
fn creator_request_url(api: &str) -> String {
    let has_override = std::env::var("XHS_EDITH_BASE_URL_OVERRIDE")
        .ok()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if api.starts_with("/web_api/sns/capa/") && !has_override {
        format!("https://creator.xiaohongshu.com{api}")
    } else {
        full_url(api)
    }
}

async fn send_creator_typed(
    session: &mut Session,
    api: &str,
    method: &str,
    data_json: &str,
    is_put: bool,
) -> Result<serde_json::Value, crate::error::ApiError> {
    use crate::creator::with_creator_origin;
    use crate::error::{ApiError, ErrorKind};

    let body_arg = if method.eq_ignore_ascii_case("GET") { "" } else { data_json };
    let (headers_raw, _) = signed_request_params(session, api, body_arg, method, &SignOverrides::default())
        .map_err(|e| ApiError {
            kind: ErrorKind::Business,
            code: None,
            message: format!("签名失败: {e}"),
            verify_type: None,
            verify_uuid: None,
        })?;
    let headers = with_creator_origin(headers_raw);
    let url = creator_request_url(api);
    let body_opt = if method.eq_ignore_ascii_case("GET") { None } else { Some(data_json) };
    let raw = send_request(&session.client, method, &url, &headers, body_opt, Some(Duration::from_secs(30)))
        .await
        .map_err(|e| {
            let prefix = if is_put { "UNCERTAIN_PUT: " } else { "" };
            ApiError {
                kind: ErrorKind::Business,
                code: None,
                message: format!("{prefix}{method} 网络请求失败（结果不确定，绝不重试）: {e}"),
                verify_type: None,
                verify_uuid: None,
            }
        })?;
    merge_response_cookies(session, &raw.set_cookies, &host_of(&url));
    let result = crate::error::classify_response(raw.status, &raw.body, &raw.headers);
    // PUT 的结果不确定语义：2xx 但响应非 JSON，或网关 5xx（请求可能已到达后端）。
    // 一律打 UNCERTAIN_PUT 前缀，避免被当成普通失败诱导调用方重发；风控/登录错误（非 Business）不在此列。
    if is_put {
        if let Err(err) = &result {
            let is_5xx = raw.status >= 500;
            let is_2xx_non_json = (200..300).contains(&raw.status)
                && serde_json::from_str::<serde_json::Value>(&raw.body).is_err();
            if err.kind == ErrorKind::Business
                && !err.message.starts_with("UNCERTAIN_PUT: ")
                && (is_2xx_non_json || is_5xx)
            {
                return Err(ApiError {
                    kind: err.kind,
                    code: err.code,
                    message: format!("UNCERTAIN_PUT: {}", err.message),
                    verify_type: err.verify_type.clone(),
                    verify_uuid: err.verify_uuid.clone(),
                });
            }
        }
    }
    result
}

/// 带 creator Origin/Referer 的只读 GET，返回完整 envelope Value，单次请求不重试。
pub async fn get_creator_api_typed(
    session: &mut Session,
    api: &str,
) -> Result<serde_json::Value, crate::error::ApiError> {
    send_creator_typed(session, api, "GET", "", false).await
}

/// 带 creator Origin/Referer 的 PUT 更新，单次请求绝不重试；合并 Set-Cookie；分类错误。
pub async fn put_api_typed(
    session: &mut Session,
    api: &str,
    data_json: &str,
) -> Result<serde_json::Value, crate::error::ApiError> {
    send_creator_typed(session, api, "PUT", data_json, true).await
}

/// 发送带类型的 GET 请求（只读探针或会话引导检查用，单次不重试）。
pub async fn get_api_typed(
    session: &mut Session,
    api: &str,
) -> Result<serde_json::Value, crate::error::ApiError> {
    let overrides = SignOverrides::default();
    let (headers, _) = signed_request_params(session, api, "", "GET", &overrides).map_err(|e| {
        crate::error::ApiError {
            kind: crate::error::ErrorKind::Business,
            code: None,
            message: e,
            verify_type: None,
            verify_uuid: None,
        }
    })?;
    let url = full_url(api);
    let client = session.client.clone();
    let host = host_of(&url);
    let raw = send_request(&client, "GET", &url, &headers, None, None).await.map_err(|e| crate::error::ApiError {
        kind: crate::error::ErrorKind::Business,
        code: None,
        message: e,
        verify_type: None,
        verify_uuid: None,
    })?;
    if !raw.set_cookies.is_empty() {
        merge_response_cookies(session, &raw.set_cookies, &host);
    }
    crate::error::classify_response(raw.status, &raw.body, &raw.headers)
}

/// GET 并解析 JSON（异步）。
pub async fn get_json_async(session: &mut Session, api: &str) -> Result<serde_json::Value, String> {
    request_json_async(session, api, "", "GET").await
}

/// POST 并解析 JSON（异步）。
pub async fn post_json_async(
    session: &mut Session,
    api: &str,
    data_json: &str,
) -> Result<serde_json::Value, String> {
    request_json_async(session, api, data_json, "POST").await
}

/// 把异步 future 同步执行：兼容无 runtime、current-thread 与 multi-thread 上下文。
pub fn block_on<F, T>(fut: F) -> T
where
    F: Future<Output = T> + Send,
    T: Send,
{
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => match handle.runtime_flavor() {
            tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(|| handle.block_on(fut))
            }
            _ => std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .expect("build tokio current_thread runtime")
                            .block_on(fut)
                    })
                    .join()
                    .expect("block_on thread panicked")
            }),
        },
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio current_thread runtime")
            .block_on(fut),
    }
}

/// POST JSON 字符串并返回解析后的 JSON。
pub fn post_json(
    session: &mut Session,
    api: &str,
    data_json: &str,
) -> Result<serde_json::Value, String> {
    block_on(post_json_async(session, api, data_json))
}

/// GET 并返回解析后的 JSON。
pub fn get_json(session: &mut Session, api: &str) -> Result<serde_json::Value, String> {
    block_on(get_json_async(session, api))
}

/// 让 http 模块也能直接调用 bootstrap，方便 Task 6 引用。
pub use crate::session::bootstrap;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_url_masks_query_values_and_fragment() {
        let u = "https://edith.xiaohongshu.com/api/sns/web/v1/login/check_code?phone=13800138000&zone=86&code=123456#frag";
        let safe = redact_url(u);
        assert_eq!(
            safe,
            "https://edith.xiaohongshu.com/api/sns/web/v1/login/check_code?phone=***&zone=***&code=***"
        );
        assert!(!safe.contains("13800138000"));
        assert!(!safe.contains("123456"));
        assert!(!safe.contains("frag"));
        assert_eq!(redact_url("https://example.com/a/b"), "https://example.com/a/b");
        assert_eq!(redact_url("https://example.com/a?x=1"), "https://example.com/a?x=***");
    }

    #[test]
    fn parse_json_body_error_hides_query_secret() {
        let url = "https://edith.xiaohongshu.com/api/sns/web/v1/login/check_code?phone=13800138000&code=123456";
        let err = parse_json_body(500, "oops", url).unwrap_err();
        assert!(!err.contains("123456"), "{err}");
        assert!(!err.contains("13800138000"), "{err}");
        assert!(err.contains("code=***"), "{err}");
        let err = parse_json_body(200, "not-json", url).unwrap_err();
        assert!(!err.contains("123456"), "{err}");
        assert!(err.contains("code=***"), "{err}");
    }

    #[test]
    fn scrub_url_replaces_wreq_uri_echo() {
        let url = "https://edith.xiaohongshu.com/api/x?code=123456";
        let safe = redact_url(url);
        let detail = format!("error sending request for uri ({url}): timeout");
        let scrubbed = scrub_url(&detail, url, &safe);
        assert!(!scrubbed.contains("123456"), "{scrubbed}");
        assert!(scrubbed.contains("code=***"), "{scrubbed}");
    }
}
