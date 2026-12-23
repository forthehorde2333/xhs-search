//! 统一业务/风控/登录失效错误分类（保留退出码语义，不把类型抹成字符串）。

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Business,
    NotLoggedIn,
    RiskBlocked,
    LoginExpired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub kind: ErrorKind,
    pub code: Option<i64>,
    pub message: String,
    pub verify_type: Option<String>,
    pub verify_uuid: Option<String>,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

pub fn exit_code_of(e: &ApiError) -> i32 {
    match e.kind {
        ErrorKind::RiskBlocked => 5,
        ErrorKind::LoginExpired | ErrorKind::NotLoggedIn => 3,
        ErrorKind::Business => 1,
    }
}

fn header_lookup(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn risk_err(msg: &str, headers: &[(String, String)]) -> ApiError {
    ApiError {
        kind: ErrorKind::RiskBlocked,
        code: None,
        message: msg.to_string(),
        verify_type: header_lookup(headers, "verifytype"),
        verify_uuid: header_lookup(headers, "verifyuuid"),
    }
}

pub fn classify_response(status: u16, body: &str, headers: &[(String, String)]) -> Result<Value, ApiError> {
    if status == 461 || status == 471 {
        return Err(risk_err(
            "触发风控验证码（HTTP 461/471）。切勿重发写请求；请用 App 扫码人工验证（risk-verify）或稍后冷却再试",
            headers,
        ));
    }
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    if let Some(v) = &parsed {
        let code = v.get("code").and_then(|c| c.as_i64());
        if code == Some(-100) {
            return Err(ApiError {
                kind: ErrorKind::LoginExpired,
                code,
                message: "登录态已过期或未登录（code=-100），请重新执行 login send / login verify".to_string(),
                verify_type: None,
                verify_uuid: None,
            });
        }
        if code == Some(300012) || code == Some(300015) {
            return Err(risk_err(
                "触发小红书 IP/签名风控拦截（code 300012/300015）。请停止请求并稍后重试",
                headers,
            ).tap_code(code));
        }
        let success = v.get("success").and_then(|s| s.as_bool());
        let is_err_status = matches!(v.get("status").and_then(|s| s.as_str()), Some("error" | "fail" | "failed"));
        let failed = success == Some(false) || is_err_status || (code.is_some() && code != Some(0));
        if failed {
            let msg = v
                .get("msg")
                .and_then(|m| m.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(200).collect::<String>())
                .unwrap_or_else(|| format!("业务请求失败（code={code:?}）"));
            return Err(ApiError {
                kind: ErrorKind::Business,
                code,
                message: msg,
                verify_type: header_lookup(headers, "verifytype"),
                verify_uuid: header_lookup(headers, "verifyuuid"),
            });
        }
    }
    if !(200..300).contains(&status) {
        let snippet: String = body.chars().take(200).collect();
        return Err(ApiError {
            kind: ErrorKind::Business,
            code: None,
            message: format!("HTTP {status}: {snippet}"),
            verify_type: None,
            verify_uuid: None,
        });
    }
    match parsed {
        Some(v) => Ok(v),
        None => Err(ApiError {
            kind: ErrorKind::Business,
            code: None,
            message: "响应不是合法 JSON".to_string(),
            verify_type: None,
            verify_uuid: None,
        }),
    }
}

impl ApiError {
    fn tap_code(mut self, code: Option<i64>) -> Self {
        self.code = code;
        self
    }
}
