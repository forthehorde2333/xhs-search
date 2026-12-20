//! 当前用户接口。

use crate::http::get_json_async;
use crate::session::Session;

const USER_ME_API: &str = "/api/sns/web/v2/user/me";

/// 读取当前登录用户 user_id；响应未返回时 Ok(None)。
pub async fn user_me(s: &mut Session) -> Result<Option<String>, String> {
    let v = get_json_async(s, USER_ME_API).await?;
    let uid = v
        .get("data")
        .and_then(|d| d.get("user_id"))
        .and_then(|x| x.as_str())
        .filter(|x| !x.is_empty())
        .map(|x| x.to_string());
    Ok(uid)
}
