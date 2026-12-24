//! CLI 子命令：search / fetch / check / --selftest。

use std::path::Path;
use std::time::Duration;

use chrono::Local;
use serde::Serialize;

use crate::api::{
    Comment, Note, SearchRow, SubComment, get_comments, get_comments_first_page_typed, get_note,
    get_note_typed, parse_note_url, search_notes,
};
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
    if let Err(e) = crate::token_index::save_search_tokens(&session.home.root, &rows) {
        eprintln!("[warn] 更新 xsec_token 索引失败: {e}");
    }
    println!("[dir] {}", dir.display());
    println!(
        "[搜索 {}ms] 命中 {} 条 —— 挑出相关的，然后：",
        now_ms() - t0,
        rows.len()
    );
    println!("  xhs-cli.exe fetch \"{}\" --picks 1,3,5", dir.display());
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


/// 合法的纯 note_id：长度 1..=32 且全部为 ASCII 字母数字。
fn is_valid_bare_note_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric())
}

fn looks_like_http_url(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// 解析一个 target：URL 用 parse_note_url 提取 note_id/xsec_token；
/// 纯 ID（非空、仅 ASCII 字母数字、长度 1..=32）查 explicit_token 或缓存 token；
/// 两者都没有返回 Err 提示文案。返回 (note_id, xsec_token)。
pub fn resolve_note_target(
    target: &str,
    explicit_token: Option<&str>,
    cached_token: Option<&str>,
) -> Result<(String, String), String> {
    let trimmed = target.trim();
    if looks_like_http_url(trimmed) {
        let parsed = parse_note_url(trimmed);
        if !is_valid_bare_note_id(&parsed.note_id) {
            return Err(format!("笔记 URL 中的 note_id 非法: {trimmed}"));
        }
        for cand in [
            Some(parsed.xsec_token.as_str()),
            explicit_token,
            cached_token,
        ]
        .into_iter()
        .flatten()
        {
            let t = cand.trim();
            if !t.is_empty() {
                return Ok((parsed.note_id, t.to_string()));
            }
        }
        return Err(format!("缺少 xsec_token：URL 未携带 token，本地也无缓存（{trimmed}）"));
    }
    if !is_valid_bare_note_id(trimmed) {
        return Err(format!(
            "非法 note_id（仅允许 1..=32 位 ASCII 字母数字）: {target:?}"
        ));
    }
    for cand in [explicit_token, cached_token].into_iter().flatten() {
        let t = cand.trim();
        if !t.is_empty() {
            return Ok((trimmed.to_string(), t.to_string()));
        }
    }
    Err(format!(
        "缺少 xsec_token：note_id {trimmed} 不在本地索引中，请传完整 URL（带 xsec_token）或 --token"
    ))
}

pub struct FetchNoteOptions {
    pub targets: Vec<String>,
    pub token: Option<String>,
    pub comments: bool,
    pub images: bool,
    pub out_dir: Option<std::path::PathBuf>,
}

/// fetch --note 直读模式：只读拉笔记详情、可选第一页评论与图片并落盘。
pub async fn cmd_fetch_note(env: Option<&str>, opts: FetchNoteOptions) -> i32 {
    if opts.targets.is_empty() {
        eprintln!("参数错误：--note 至少指定一个笔记 URL 或 note_id");
        return 2;
    }
    if opts.token.is_some() && opts.targets.len() != 1 {
        eprintln!("参数错误：--token 仅在单个 --note 时可用");
        return 2;
    }
    let home_root = resolve_home(env);
    let mut resolved: Vec<(String, String)> = Vec::with_capacity(opts.targets.len());
    for target in &opts.targets {
        // 先从 target 提取候选 note_id 用于查缓存；非法格式在 resolve_note_target 中被拒绝。
        let trimmed = target.trim();
        let cache_key = if looks_like_http_url(trimmed) {
            parse_note_url(trimmed).note_id
        } else {
            trimmed.to_string()
        };
        let cached = lookup_cached_token(&home_root, &cache_key);
        let explicit = if opts.targets.len() == 1 {
            opts.token.as_deref()
        } else {
            None
        };
        match resolve_note_target(target, explicit, cached.as_deref()) {
            Ok(pair) => resolved.push(pair),
            Err(msg) => {
                eprintln!("{msg}");
                // 非法格式属本地参数错误（2）；合法 note_id/URL 但缺 token 属运行前置失败（1），且零网络。
                return if msg.starts_with("非法") || msg.starts_with("笔记 URL 中的 note_id 非法") {
                    2
                } else {
                    1
                };
            }
        }
    }

    let mut session = match build_session(env) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if let Err(e) = crate::session::bootstrap_typed(&mut session).await {
        let code = crate::error::exit_code_of(&e);
        eprintln!("{}", format_api_error_brief(&e));
        return code;
    }

    let img_client = if opts.images {
        match build_image_client() {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
    } else {
        None
    };

    let multi = resolved.len() > 1;
    let total = resolved.len();
    let mut ok_count = 0usize;
    let mut fail_count = 0usize;
    for (i, (note_id, token)) in resolved.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
        let url = format!(
            "https://www.xiaohongshu.com/explore/{note_id}?xsec_token={token}&xsec_source=pc_search"
        );
        let dir = match &opts.out_dir {
            Some(base) => {
                if multi {
                    base.join(note_id)
                } else {
                    base.clone()
                }
            }
            None => {
                let base_name = if multi {
                    format!("note-multi-{}", now_stamp(Local::now()))
                } else {
                    format!("note-{note_id}-{}", now_stamp(Local::now()))
                };
                let folder = session.home.root.join(base_name);
                if multi {
                    folder.join(note_id)
                } else {
                    folder
                }
            }
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            fail_count += 1;
            eprintln!("创建目录失败 {}: {e}", dir.display());
            continue;
        }
        let note = match get_note_typed(&mut session, &url).await {
            Ok(n) => n,
            Err(e) => {
                let code = crate::error::exit_code_of(&e);
                eprintln!("  [{note_id}] {}", format_api_error_brief(&e));
                if code == 5 || code == 3 {
                    return code;
                }
                fail_count += 1;
                continue;
            }
        };
        let comments = if opts.comments {
            match get_comments_first_page_typed(&mut session, &url).await {
                Ok(c) => c,
                Err(e) => {
                    let code = crate::error::exit_code_of(&e);
                    if code == 5 || code == 3 {
                        eprintln!("  [{note_id}] {}", format_api_error_brief(&e));
                        return code;
                    }
                    eprintln!("[warn] 拉取第一页评论失败（{note_id}）: {}", e.message);
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        let write_result: Result<Vec<(String, u64)>, String> = async {
            let big = match (&img_client, note.images.is_empty()) {
                (Some(client), false) => {
                    let img_dir = dir.join("images");
                    std::fs::create_dir_all(&img_dir)
                        .map_err(|e| format!("创建图片目录失败 {}: {e}", img_dir.display()))?;
                    download_images(client, &note.images, &img_dir, note_id).await
                }
                _ => Vec::new(),
            };
            let note_json = to_pretty_one_space(&serde_json::json!({
                "note": note,
                "comments": comments,
            }))?;
            let json_path = dir.join("note.json");
            std::fs::write(&json_path, note_json)
                .map_err(|e| format!("写 {} 失败: {e}", json_path.display()))?;
            let md = note_to_markdown(&note, &comments, 1, &big);
            let md_path = dir.join("笔记.md");
            std::fs::write(&md_path, md)
                .map_err(|e| format!("写 {} 失败: {e}", md_path.display()))?;
            Ok(big)
        }
        .await;
        match write_result {
            Ok(big) => {
                if let Err(e) = crate::token_index::save_single_token(&session.home.root, note_id, token) {
                    eprintln!("[warn] 更新 xsec_token 索引失败: {e}");
                }
                let title = if note.title.is_empty() { "(无标题)" } else { &note.title };
                println!(
                    "  [{}/{}] {} | 赞 {} | 评论 {} 条（落盘 {} 条） | 大图 {} 张",
                    ok_count + 1,
                    total,
                    title.chars().take(28).collect::<String>(),
                    note.liked,
                    note.comments,
                    comments.len(),
                    big.len()
                );
                println!("[dir] {}", dir.display());
                println!("[md] {}", dir.join("笔记.md").display());
                ok_count += 1;
            }
            Err(e) => {
                fail_count += 1;
                eprintln!("  [{note_id}] 落盘失败: {e}");
            }
        }
    }
    println!("[fetch --note 完成] 成功 {ok_count}/{total}，失败 {fail_count}");
    if fail_count == total { 1 } else { 0 }
}

fn format_api_error_brief(e: &crate::error::ApiError) -> String {
    let mut s = e.message.clone();
    if let Some(vt) = &e.verify_type {
        s.push_str(&format!(" verify_type={vt}"));
    }
    if let Some(vu) = &e.verify_uuid {
        s.push_str(&format!(" verify_uuid={vu}"));
    }
    s
}

fn lookup_cached_token(home_root: &Path, note_id: &str) -> Option<String> {
    if !is_valid_bare_note_id(note_id) {
        return None;
    }
    crate::token_index::lookup_token(home_root, note_id)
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
        tags: Vec::new(),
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
    println!("[xhs-cli] selftest OK");
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Paths;
    use std::path::PathBuf;

    fn tmp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xhs-cli-cli-check-{}-{}",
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
