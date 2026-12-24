use chrono::{Local, TimeZone};
use xhs_cli::api::{Comment, Note, SearchRow, SubComment};
use xhs_cli::output::{note_to_markdown, now_stamp, parse_picks, row_line, safe_name, url_of};

fn sample_row() -> SearchRow {
    SearchRow {
        id: "abc123".to_string(),
        share: "tk".to_string(),
        title: "T".to_string(),
        user: "u".to_string(),
        r#type: "normal".to_string(),
        liked: 735,
        collected: 558,
        comments: 64,
        images: 5,
    }
}

#[test]
fn row_line_matches_js_pad_start() {
    let row = sample_row();
    assert_eq!(
        row_line(1, &row),
        "[1] 收藏  558 · 赞  735 · 评  64 · 图  5 | T"
    );
}

#[test]
fn row_line_uses_placeholder_for_empty_title() {
    let mut row = sample_row();
    row.title = String::new();
    assert!(row_line(2, &row).ends_with("| (无标题)"));
}

fn sample_note() -> Note {
    Note {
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
    }
}

fn sample_comments() -> Vec<Comment> {
    vec![Comment {
        content: "高".to_string(),
        likes: 41,
        ip: "北京".to_string(),
        user: "a".to_string(),
        sub: vec![SubComment {
            content: "楼".to_string(),
            likes: 2,
            user: "b".to_string(),
        }],
    }]
}

#[test]
fn note_to_markdown_selftest_assertions() {
    let md = note_to_markdown(
        &sample_note(),
        &sample_comments(),
        1,
        &[("x.webp".to_string(), 190000)],
    );
    assert!(md.contains("## 1. T"), "{md}");
    assert!(md.contains("↳ b：楼"), "{md}");
    assert!(md.contains("x.webp"), "{md}");
    assert!(!md.contains("undefined"), "{md}");
}

#[test]
fn note_to_markdown_exact_layout() {
    let md = note_to_markdown(
        &sample_note(),
        &sample_comments(),
        1,
        &[("x.webp".to_string(), 190000)],
    );
    let expected = [
        "## 1. T",
        "",
        "- 作者：u · 天津 · 收藏 1 · 赞 9 · 评论 2",
        "",
        "D",
        "",
        "### 评论（1 条，按点赞排序，含楼中楼）",
        "",
        "- **41** | a（北京）：高",
        "  - ↳ b：楼",
        "",
        "图片（已下载，含信息的多为大图）：",
        "- `x.webp` （186 KB）",
        "",
    ]
    .join("\n");
    assert_eq!(md, expected);
}

#[test]
fn note_to_markdown_handles_empty_parts() {
    let note = Note {
        title: String::new(),
        desc: String::new(),
        user: String::new(),
        ip: String::new(),
        r#type: String::new(),
        liked: 0,
        collected: 0,
        comments: 0,
        images: Vec::new(),
        tags: Vec::new(),
    };
    let md = note_to_markdown(&note, &[], 2, &[]);
    assert_eq!(md, "## 2. (无标题)\n\n- 作者：? ·  · 收藏 0 · 赞 0 · 评论 0\n");
    assert!(!md.contains("undefined"));
    assert!(!md.contains("评论（"));
}

#[test]
fn safe_name_replaces_illegal_chars_and_truncates() {
    assert_eq!(safe_name("a/b:c"), "a_b_c");
    assert_eq!(safe_name("a\\b:c*d?e\"f<g>h|i"), "a_b_c_d_e_f_g_h_i");
    let long = "a".repeat(50);
    assert_eq!(safe_name(&long), "a".repeat(40));
    let cjk = "中".repeat(45);
    assert_eq!(safe_name(&cjk).chars().count(), 40);
    // 截断按 UTF-16 code unit 对齐 JS slice(0, 40)：38 个 ASCII + emoji（2 units）正好 40。
    let emoji = format!("{}😀{}", "a".repeat(38), "b".repeat(5));
    let out = safe_name(&emoji);
    assert_eq!(out.encode_utf16().count(), 40);
    assert_eq!(out, format!("{}😀", "a".repeat(38)));
    // 39 个 ASCII + emoji 会超过 40 units，emoji 被整体丢弃。
    let emoji2 = format!("{}😀{}", "a".repeat(39), "b".repeat(5));
    let out2 = safe_name(&emoji2);
    assert_eq!(out2.encode_utf16().count(), 39);
    assert_eq!(out2, "a".repeat(39));
}

#[test]
fn url_of_builds_explore_url() {
    assert_eq!(
        url_of("abc123", "tk"),
        "https://www.xiaohongshu.com/explore/abc123?xsec_token=tk"
    );
}

#[test]
fn now_stamp_formats_fixed_local_time() {
    let t = Local.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    assert_eq!(now_stamp(t), "20260102-030405");
}

#[test]
fn parse_picks_filters_and_preserves_order() {
    assert!(parse_picks("", 5).is_empty());
    assert!(parse_picks("0,9", 5).is_empty());
    assert_eq!(parse_picks("1,3,9", 5), vec![1, 3]);
    assert_eq!(parse_picks(" 2 , 1 ", 5), vec![2, 1]);
    assert_eq!(parse_picks("1,1", 5), vec![1, 1]);
    assert_eq!(parse_picks("5", 5), vec![5]);
    assert_eq!(parse_picks("abc,2", 5), vec![2]);
}
