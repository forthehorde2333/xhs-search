//! CLI 子命令：search / fetch / check / --selftest。

use std::path::Path;
use std::time::Duration;

use chrono::Local;
use serde::Serialize;

use crate::api::{Comment, Note, SearchRow, SubComment, get_comments, get_note, search_notes};
use crate::config::{read_cookies, resolve_home, resolve_paths};
use crate::output::{note_to_markdown, now_stamp, parse_picks, row_line, safe_name, url_of};
use crate::session::{bootstrap, build_session};
use crate::state::now_ms;

const IMAGE_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/148.0 Safari/537.36";
const IMAGE_REFERER: &str = "https://www.xiaohongshu.com/";
const IMAGE_TIMEOUT: Duration = Duration::from_secs(25);
const IMAGE_MIN_BYTES: usize = 60000;

/// 与 JS `JSON.stringify(rows, null, 1)` 一致：1 空格缩进。
fn to_pretty_one_space<T: Serialize>(v: &T) -> Result<String, String> {
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    v.serialize(&mut ser).map_err(|e| format!("序列化失败: {e}"))?;
    String::from_utf8(buf).map_err(|e| format!("序列化输出非 UTF-8: {e}"))
}

/// 搜索并落盘 feeds.json / feeds-index.txt，打印精简清单。
pub async fn cmd_search(env: Option<&str>, keyword: &str, count: usize) -> i32 {
    let t0 = now_ms();
    let mut session = match build_session(env) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if let Err(e) = bootstrap(&mut session).await {
        eprintln!("{e}");
        return 1;
    }
    let rows = match search_notes(&mut session, keyword, count).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if rows.is_empty() {
        println!("[零结果 {}ms] 「{keyword}」没搜到 —— 换个词再试。", now_ms() - t0);
        return 4;
    }
    let dir = session
        .home
        .root
        .join(format!("{}-{}", safe_name(keyword), now_stamp(Local::now())));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("创建目录失败 {}: {e}", dir.display());
        return 1;
    }
    let feeds_json = match to_pretty_one_space(&rows) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("序列化 feeds 失败: {e}");
            return 1;
        }
    };
    if let Err(e) = std::fs::write(dir.join("feeds.json"), feeds_json) {
        eprintln!("写 feeds.json 失败: {e}");
        return 1;
    }
    let lines: Vec<String> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| row_line(i + 1, r))
        .collect();
    let index_text = lines.join("\n");
    if let Err(e) = std::fs::write(dir.join("feeds-index.txt"), index_text) {
        eprintln!("写 feeds-index.txt 失败: {e}");
        return 1;
    }
    println!("[dir] {}", dir.display());
    println!(
        "[搜索 {}ms] 命中 {} 条 —— 挑出相关的，然后：",
        now_ms() - t0,
        rows.len()
    );
    println!("  xhs-search.exe fetch \"{}\" --picks 1,3,5", dir.display());
    println!();
    println!("{}", lines.join("\n"));
    0
}

fn build_image_client() -> Result<wreq::Client, String> {
    wreq::Client::builder()
        .emulation(wreq_util::Emulation::Chrome149)
        .timeout(IMAGE_TIMEOUT)
        .build()
        .map_err(|e| format!("图片 client 构造失败: {e}"))
}

async fn fetch_image(client: &wreq::Client, url: &str) -> Result<Vec<u8>, String> {
    let mut hmap = wreq::header::HeaderMap::new();
    hmap.insert(
        wreq::header::HeaderName::from_static("referer"),
        wreq::header::HeaderValue::from_static(IMAGE_REFERER),
    );
    hmap.insert(
        wreq::header::HeaderName::from_static("user-agent"),
        wreq::header::HeaderValue::from_static(IMAGE_UA),
    );
    let resp = client
        .get(url)
        .default_headers(false)
        .headers(hmap)
        .timeout(IMAGE_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("图片请求失败 {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读图失败 {url}: {e}"))?;
    Ok(bytes.to_vec())
}

/// 图片文件名里的 id 净化：只保留 ASCII 字母数字、下划线与连字符，
/// 其余字符（含路径分隔符、`..`、控制字符）替换为 `_`；空结果回退 `note`。
fn safe_note_id_for_file(id: &str) -> String {
    let out: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.chars().all(|c| c == '_') {
        "note".to_string()
    } else {
        out
    }
}

/// 下载一张笔记的全部图片；返回写入成功的 (path, bytes)。
async fn download_images(
    client: &wreq::Client,
    images: &[String],
    img_dir: &Path,
    note_id: &str,
) -> Vec<(String, u64)> {
    let mut big: Vec<(String, u64)> = Vec::new();
    let safe_id = safe_note_id_for_file(note_id);
    for (i, url) in images.iter().enumerate() {
        if url.is_empty() {
            continue;
        }
        let dest = img_dir.join(format!("{safe_id}-{:02}.webp", i + 1));
        let bytes = match fetch_image(client, url).await {
            Ok(b) => b,
            Err(_) => continue,
        };
        if bytes.len() < IMAGE_MIN_BYTES {
            continue;
        }
        if std::fs::write(&dest, &bytes).is_ok() {
            big.push((dest.display().to_string(), bytes.len() as u64));
        }
    }
    big
}

struct OkEntry {
    note: Note,
    comments: Vec<Comment>,
    big: Vec<(String, u64)>,
}

/// 逐条取详情 + 评论 + 下图，汇总 Markdown。
pub async fn cmd_fetch(env: Option<&str>, dir: &str, picks: &str) -> i32 {
    let dir_path = Path::new(dir);
    let feeds_text = match std::fs::read_to_string(dir_path.join("feeds.json")) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("读 feeds.json 失败 {}: {e}", dir_path.join("feeds.json").display());
            return 1;
        }
    };
    let feeds: Vec<SearchRow> = match serde_json::from_str(&feeds_text) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("解析 feeds.json 失败: {e}");
            return 1;
        }
    };
    let picks = parse_picks(picks, feeds.len());
    if picks.is_empty() {
        println!("--picks 为空或越界；feeds 共 {} 条", feeds.len());
        return 2;
    }
    let img_dir = dir_path.join("图");
    if let Err(e) = std::fs::create_dir_all(&img_dir) {
        eprintln!("创建图片目录失败 {}: {e}", img_dir.display());
        return 1;
    }
    let mut session = match build_session(env) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if let Err(e) = bootstrap(&mut session).await {
        eprintln!("{e}");
        return 1;
    }
    let img_client = match build_image_client() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let t0 = now_ms();
    let mut ok: Vec<OkEntry> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for n in &picks {
        let row = &feeds[n - 1];
        let url = url_of(&row.id, &row.share);
        let result: Result<(), String> = async {
            let note = get_note(&mut session, &url).await?;
            let comments = get_comments(&mut session, &url).await?;
            let big = download_images(&img_client, &note.images, &img_dir, &row.id).await;
            let title_src = if note.title.is_empty() {
                row.title.as_str()
            } else {
                note.title.as_str()
            };
            let title: String = title_src.chars().take(28).collect();
            println!(
                "  [{n}] {title} | 评论 {} 条 | 大图 {} 张",
                comments.len(),
                big.len()
            );
            ok.push(OkEntry {
                note,
                comments,
                big,
            });
            Ok(())
        }
        .await;
        if let Err(msg) = result {
            bad.push(format!("[{n}] {msg}"));
        }
    }
    let base = dir_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut md: Vec<String> = vec![format!("# {base}"), String::new()];
    for (i, r) in ok.iter().enumerate() {
        md.push(note_to_markdown(&r.note, &r.comments, i + 1, &r.big));
    }
    let md_path = dir_path.join(format!("笔记-{}.md", safe_name(&base)));
    if let Err(e) = std::fs::write(&md_path, md.join("\n")) {
        eprintln!("写 Markdown 失败 {}: {e}", md_path.display());
        return 1;
    }
    println!("[md] {}", md_path.display());
    println!(
        "[完成 {:.1}s] 成功 {}/{}，失败 {}",
        (now_ms() - t0) as f64 / 1000.0,
        ok.len(),
        picks.len(),
        bad.len()
    );
    for b in &bad {
        println!("  {b}");
    }
    if bad.len() == picks.len() { 1 } else { 0 }
}

/// 收集缺件清单：源码文件、cookies.json 及必需 cookie（a1 / web_session / gid）。
fn missing_deps(paths: &crate::config::Paths) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    let api_file = paths.spider.join("apis").join("xhs_pc_apis.py");
    if !api_file.exists() {
        missing.push(format!("源码: {}", paths.spider.display()));
    }
    if !paths.cookie.exists() {
        missing.push(format!("cookies: {}", paths.cookie.display()));
    } else {
        match read_cookies(&paths.cookie) {
            Ok(cookies) => {
                let has = |name: &str| cookies.iter().any(|c| c.name == name && !c.value.is_empty());
                if !has("a1") {
                    missing.push(format!("cookies: {}（缺 a1）", paths.cookie.display()));
                }
                if !has("web_session") {
                    missing.push(format!("cookies: {}（缺 web_session）", paths.cookie.display()));
                }
                if !has("gid") {
                    missing.push(format!("cookies: {}（缺 gid）", paths.cookie.display()));
                }
            }
            Err(e) => missing.push(format!("cookies: {}（{e}）", paths.cookie.display())),
        }
    }
    missing
}

/// 只检查依赖是否就位（不联网）；缺件也退出 0。
pub fn cmd_check(env: Option<&str>) -> i32 {
    let paths = resolve_paths(env);
    let missing = missing_deps(&paths);
    if missing.is_empty() {
        println!("[check] 依赖就位（源码 + cookies）");
    } else {
        println!("[check] 缺件：\n  {}", missing.join("\n  "));
    }
    0
}

/// 纯函数自检。
pub fn selftest() -> i32 {
    assert_eq!(safe_name("a/b:c"), "a_b_c", "目录名要净化");
    assert_eq!(
        url_of("abc123", "tk"),
        "https://www.xiaohongshu.com/explore/abc123?xsec_token=tk",
        "URL 由 id + share 拼出"
    );
    let row = SearchRow {
        id: "abc123".to_string(),
        share: "tk".to_string(),
        title: "T".to_string(),
        user: "u".to_string(),
        r#type: "normal".to_string(),
        liked: 735,
        collected: 558,
        comments: 64,
        images: 5,
    };
    let line = row_line(1, &row);
    assert!(line.starts_with("[1] 收藏  558"), "清单行格式：{line}");
    assert!(line.contains("图  5"), "清单要带图片数");
    let note = Note {
        title: "T".to_string(),
        desc: "D".to_string(),
        user: "u".to_string(),
        ip: "天津".to_string(),
        r#type: "normal".to_string(),
        liked: 9,
        collected: 1,
        comments: 2,
        images: Vec::new(),
    };
    let comments = vec![Comment {
        content: "高".to_string(),
        likes: 41,
        ip: "北京".to_string(),
        user: "a".to_string(),
        sub: vec![SubComment {
            content: "楼".to_string(),
            likes: 2,
            user: "b".to_string(),
        }],
    }];
    let md = note_to_markdown(
        &note,
        &comments,
        1,
        &[("x.webp".to_string(), 190000)],
    );
    assert!(md.contains("## 1. T"), "md 要有标题行");
    assert!(md.contains("↳ b：楼"), "md 要带楼中楼");
    assert!(md.contains("x.webp"), "md 要列出已下载的大图");
    assert!(!md.contains("undefined"), "md 里不能出现 undefined");
    assert_eq!(
        resolve_home(Some("/tmp/x")),
        std::path::PathBuf::from("/tmp/x"),
        "XHS_HOME 优先"
    );
    assert!(
        resolve_home(None).ends_with(".xhs-search"),
        "缺 XHS_HOME 时回退到 home 下"
    );
    println!("[xhs-search] selftest OK");
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Paths;
    use std::path::PathBuf;

    fn tmp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xhs-search-rs-cli-check-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("spider").join("apis")).unwrap();
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("spider").join("apis").join("xhs_pc_apis.py"), "").unwrap();
        dir
    }

    fn paths_of(dir: &Path) -> Paths {
        Paths {
            root: dir.to_path_buf(),
            spider: dir.join("spider"),
            cookie: dir.join("bin").join("cookies.json"),
        }
    }

    #[test]
    fn check_reports_missing_gid() {
        let dir = tmp_home("missing-gid");
        let paths = paths_of(&dir);
        std::fs::write(
            &paths.cookie,
            r#"{"cookies":[{"name":"a1","value":"v1"},{"name":"web_session","value":"v2"}]}"#,
        )
        .unwrap();
        let missing = missing_deps(&paths);
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert!(missing[0].contains("缺 gid"), "{missing:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_note_id_for_file_rejects_path_separators() {
        assert_eq!(safe_note_id_for_file("abc123"), "abc123");
        assert_eq!(safe_note_id_for_file("../etc/passwd"), "___etc_passwd");
        assert_eq!(safe_note_id_for_file("a\\b/c"), "a_b_c");
        assert_eq!(safe_note_id_for_file(".."), "note");
        assert_eq!(safe_note_id_for_file(""), "note");
        let out = safe_note_id_for_file("66aa11bb22cc33dd44ee55ff");
        assert_eq!(out, "66aa11bb22cc33dd44ee55ff");
    }

    #[test]
    fn check_passes_with_a1_web_session_and_gid() {
        let dir = tmp_home("complete");
        let paths = paths_of(&dir);
        std::fs::write(
            &paths.cookie,
            r#"{"cookies":[{"name":"a1","value":"v1"},{"name":"web_session","value":"v2"},{"name":"gid","value":"v3"}]}"#,
        )
        .unwrap();
        let missing = missing_deps(&paths);
        assert!(missing.is_empty(), "{missing:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
