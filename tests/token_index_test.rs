//! Task 3: xsec_token 索引测试（纯本地临时目录，不碰真实 ~/.xhs-search）。

use std::path::PathBuf;
use xhs_cli::api::SearchRow;
use xhs_cli::token_index::{load_index, lookup_token, save_search_tokens};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xhs-token-index-test-{}-{tag}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn row(id: &str, share: &str) -> SearchRow {
    SearchRow {
        id: id.to_string(),
        share: share.to_string(),
        title: String::new(),
        user: String::new(),
        r#type: "normal".into(),
        liked: 0,
        collected: 0,
        comments: 0,
        images: 0,
    }
}

#[test]
fn index_merges_updates_and_keeps_latest_500() {
    let home = tmp_home("top500");
    let initial: Vec<SearchRow> = (0..500).map(|i| row(&format!("old{i}"), &format!("tok{i}"))).collect();
    save_search_tokens(&home, &initial).unwrap();
    let newer: Vec<SearchRow> = (0..10).map(|i| row(&format!("new{i}"), &format!("newtok{i}"))).collect();
    std::thread::sleep(std::time::Duration::from_millis(20));
    save_search_tokens(&home, &newer).unwrap();

    let map = load_index(&home);
    assert_eq!(map.len(), 500, "索引应只保留最新 500 条");
    for i in 0..10 {
        assert_eq!(lookup_token(&home, &format!("new{i}")).as_deref(), Some(format!("newtok{i}").as_str()));
    }
    for i in 0..10 {
        assert!(lookup_token(&home, &format!("old{i}")).is_none(), "最旧的 old{i} 应被淘汰");
    }
    assert_eq!(lookup_token(&home, "old499").as_deref(), Some("tok499"));
    assert!(home.join("bin").join("xsec_index.json").is_file());
    assert!(!home.join("bin").join("xsec_index.json.tmp").exists(), "原子写不应残留 tmp");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn corrupt_index_file_returns_empty_without_panic() {
    let home = tmp_home("corrupt");
    std::fs::create_dir_all(home.join("bin")).unwrap();
    std::fs::write(home.join("bin").join("xsec_index.json"), b"not valid json {{{").unwrap();
    let map = load_index(&home);
    assert!(map.is_empty());
    assert_eq!(lookup_token(&home, "anything"), None);
    // 损坏文件后仍可正常写入恢复
    save_search_tokens(&home, &[row("abc", "tok-abc")]).unwrap();
    assert_eq!(lookup_token(&home, "abc").as_deref(), Some("tok-abc"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn empty_share_token_not_overwritten() {
    let home = tmp_home("no-overwrite");
    save_search_tokens(&home, &[row("note1", "tok1")]).unwrap();
    save_search_tokens(&home, &[row("note1", ""), row("note1", "   "), row("", "tok2")]).unwrap();
    assert_eq!(lookup_token(&home, "note1").as_deref(), Some("tok1"));
    assert_eq!(load_index(&home).len(), 1);
    let _ = std::fs::remove_dir_all(&home);
}
#[test]
fn concurrent_save_search_tokens_produces_valid_complete_json() {
    let home = std::sync::Arc::new(tmp_home("concurrent"));
    let handles: Vec<_> = (0..4)
        .map(|t| {
            let h = home.clone();
            std::thread::spawn(move || {
                let rows: Vec<SearchRow> = (0..20)
                    .map(|i| row(&format!("t{t}-id{i}"), &format!("tok-{t}-{i}")))
                    .collect();
                save_search_tokens(&h, &rows).expect("并发保存索引应成功");
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    let map = load_index(&home);
    assert!(map.len() >= 20, "并发写后至少应保留 20 条，实际 {}", map.len());
    assert_eq!(map.len(), 80, "跨线程互斥读-改-写不应丢条目");
    let raw = std::fs::read_to_string(home.join("bin").join("xsec_index.json")).unwrap();
    let _: serde_json::Value = serde_json::from_str(&raw).expect("索引文件必须是合法 JSON");
    // 正常释放锁后不应残留锁文件
    assert!(!home.join("bin").join("xsec_index.lock").exists(), "锁文件 Drop 时应清理");
    let _ = std::fs::remove_dir_all(&*home);
}

