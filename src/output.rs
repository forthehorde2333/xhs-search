//! 与 xhs-fetch.cjs 一致的纯输出函数（清单行、Markdown、目录名、picks 解析）。

use chrono::{DateTime, Local};

use crate::api::{Comment, Note, SearchRow};

/// 目录名净化：`\ / : * ? " < > |` 替换为 `_`，按 JS `slice(0, 40)` 的
/// UTF-16 code unit 口径截断（emoji 等补充平面字符占 2 个 code unit）。
pub fn safe_name(s: &str) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for c in s.chars() {
        let c = match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            other => other,
        };
        let w = c.len_utf16();
        if units + w > 40 {
            break;
        }
        out.push(c);
        units += w;
    }
    out
}

/// 由 id + share 拼出笔记 URL。
pub fn url_of(id: &str, share: &str) -> String {
    format!("https://www.xiaohongshu.com/explore/{id}?xsec_token={share}")
}

/// 搜索清单一行（宽度与 JS padStart 对齐）。
pub fn row_line(i: usize, r: &SearchRow) -> String {
    format!(
        "[{i}] 收藏 {:>4} · 赞 {:>4} · 评 {:>3} · 图 {:>2} | {}",
        r.collected,
        r.liked,
        r.comments,
        r.images,
        if r.title.is_empty() {
            "(无标题)"
        } else {
            &r.title
        }
    )
}

/// 一条笔记（详情 + 评论 + 已下载大图）→ Markdown 片段，逐行同 xhs-fetch.cjs:96-121。
pub fn note_to_markdown(
    note: &Note,
    comments: &[Comment],
    index: usize,
    big_images: &[(String, u64)],
) -> String {
    let mut out: Vec<String> = Vec::new();
    let title = if note.title.is_empty() {
        "(无标题)"
    } else {
        note.title.as_str()
    };
    out.push(format!("## {index}. {title}"));
    out.push(String::new());
    let user = if note.user.is_empty() {
        "?"
    } else {
        note.user.as_str()
    };
    out.push(format!(
        "- 作者：{user} · {} · 收藏 {} · 赞 {} · 评论 {}",
        note.ip, note.collected, note.liked, note.comments
    ));
    out.push(String::new());
    if !note.desc.is_empty() {
        out.push(note.desc.clone());
        out.push(String::new());
    }
    if !comments.is_empty() {
        out.push(format!(
            "### 评论（{} 条，按点赞排序，含楼中楼）",
            comments.len()
        ));
        out.push(String::new());
        for c in comments {
            out.push(format!("- **{}** | {}（{}）：{}", c.likes, c.user, c.ip, c.content));
            for s in &c.sub {
                out.push(format!("  - ↳ {}：{}", s.user, s.content));
            }
        }
        out.push(String::new());
    }
    if !big_images.is_empty() {
        out.push("图片（已下载，含信息的多为大图）：".to_string());
        for (path, bytes) in big_images {
            out.push(format!(
                "- `{path}` （{:.0} KB）",
                *bytes as f64 / 1024.0
            ));
        }
        out.push(String::new());
    }
    out.join("\n")
}

/// 本地时间戳 YYYYMMDD-HHMMSS。
pub fn now_stamp(now: DateTime<Local>) -> String {
    now.format("%Y%m%d-%H%M%S").to_string()
}

/// 解析 `--picks`：逗号分隔的 1 基下标，过滤越界；保序、不过滤重复（同 JS）。
pub fn parse_picks(s: &str, feeds_len: usize) -> Vec<usize> {
    s.split(',')
        .filter_map(parse_int_prefix)
        .filter(|n| *n >= 1 && *n as usize <= feeds_len)
        .map(|n| n as usize)
        .collect()
}

/// 模拟 JS `parseInt(s.trim(), 10)`：取前导可选符号 + 连续数字，无数字则 None。
fn parse_int_prefix(s: &str) -> Option<i64> {
    let t = s.trim();
    let bytes = t.as_bytes();
    let mut i = 0;
    let mut neg = false;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        neg = bytes[i] == b'-';
        i += 1;
    }
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return None;
    }
    let digits = std::str::from_utf8(&bytes[start..i]).ok()?;
    let n = digits.parse::<i64>().ok()?;
    Some(if neg { -n } else { n })
}
