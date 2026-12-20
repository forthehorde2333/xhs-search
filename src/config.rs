//! 路径与 cookies 配置。

use std::path::{Path, PathBuf};

/// `XHS_HOME` 优先；未设或为空串时回退到 `home_dir()/.xhs-search`。
pub fn resolve_home(env: Option<&str>) -> PathBuf {
    match env {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => home_dir().join(".xhs-search"),
    }
}

fn home_dir() -> PathBuf {
    // Windows 走 USERPROFILE，类 Unix 走 HOME，均为跨平台语义。
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// 业务数据目录：`root`、`root/spider`、`root/bin/cookies.json`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub root: PathBuf,
    pub spider: PathBuf,
    pub cookie: PathBuf,
}

pub fn resolve_paths(env: Option<&str>) -> Paths {
    let root = resolve_home(env);
    Paths {
        spider: root.join("spider"),
        cookie: root.join("bin").join("cookies.json"),
        root,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookiePair {
    pub name: String,
    pub value: String,
}

/// 读取 `{cookies:[{name,value}]}`；name 为空串的条目跳过（与 Python 桥一致）。
pub fn read_cookies(path: &Path) -> Result<Vec<CookiePair>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| format!("读不到 cookies: {}", path.display()))?;
    let root: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("cookies.json 解析失败: {e}"))?;
    let arr = root
        .get("cookies")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "cookies.json 无 cookies 数组".to_string())?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let value = item
            .get("value")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        out.push(CookiePair {
            name: name.to_string(),
            value: value.to_string(),
        });
    }
    Ok(out)
}

/// `k=v; k=v`，保序。
pub fn cookie_header(c: &[CookiePair]) -> String {
    c.iter()
        .map(|p| format!("{}={}", p.name, p.value))
        .collect::<Vec<_>>()
        .join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("xhs-search-rs-config-{}-{}.json", tag, std::process::id()))
    }

    #[test]
    fn cookie_header_preserves_order() {
        let c = vec![
            CookiePair { name: "a1".into(), value: "1".into() },
            CookiePair { name: "web_session".into(), value: "x=y".into() },
        ];
        assert_eq!(cookie_header(&c), "a1=1; web_session=x=y");
    }

    #[test]
    fn read_cookies_missing_file_reports_path() {
        let p = tmp_path("missing");
        let err = read_cookies(&p).unwrap_err();
        assert!(err.starts_with("读不到 cookies: "), "{err}");
        assert!(err.contains("xhs-search-rs-config-missing"), "{err}");
    }

    #[test]
    fn read_cookies_requires_array() {
        let p = tmp_path("noarray");
        std::fs::write(&p, r#"{"cookies":{}}"#).unwrap();
        let err = read_cookies(&p).unwrap_err();
        assert_eq!(err, "cookies.json 无 cookies 数组");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn read_cookies_parses_and_skips_empty_names() {
        let p = tmp_path("ok");
        std::fs::write(
            &p,
            r#"{"cookies":[{"name":"a1","value":"v1"},{"name":"","value":"skip"},{"name":"web_session","value":"v2"}]}"#,
        )
        .unwrap();
        let c = read_cookies(&p).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].name, "a1");
        assert_eq!(c[0].value, "v1");
        assert_eq!(c[1].name, "web_session");
        assert_eq!(cookie_header(&c), "a1=v1; web_session=v2");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn empty_env_falls_back_to_default_home() {
        assert!(resolve_home(Some("")).ends_with(".xhs-search"));
        assert!(resolve_home(None).is_absolute() || resolve_home(None).starts_with("."));
    }
}
