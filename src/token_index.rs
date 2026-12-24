//! 本地 xsec_token 轻量索引（$XHS_HOME/bin/xsec_index.json）。
//!
//! 只缓存搜索或显式笔记 URL 带来的非空 xsec_token；文件缺失或损坏一律按空表处理，
//! 绝不 panic 或阻断主流程；最多保留按更新时间最新的 500 条。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::api::SearchRow;

const MAX_ENTRIES: usize = 500;
const INDEX_SOURCE: &str = "pc_search";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenEntry {
    pub xsec_token: String,
    pub source: String,
    pub updated_at_ms: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TokenIndexFile {
    #[serde(default)]
    notes: BTreeMap<String, TokenEntry>,
}

fn index_path(home_root: &Path) -> PathBuf {
    home_root.join("bin").join("xsec_index.json")
}

pub fn load_index(home_root: &Path) -> BTreeMap<String, TokenEntry> {
    let Ok(text) = std::fs::read_to_string(index_path(home_root)) else {
        return BTreeMap::new();
    };
    serde_json::from_str::<TokenIndexFile>(&text)
        .map(|f| f.notes)
        .unwrap_or_default()
}

fn write_index(home_root: &Path, notes: &BTreeMap<String, TokenEntry>) -> Result<(), String> {
    let bin_dir = home_root.join("bin");
    std::fs::create_dir_all(&bin_dir).map_err(|e| format!("创建 {} 失败: {e}", bin_dir.display()))?;
    let mut entries: Vec<(&String, &TokenEntry)> = notes
        .iter()
        .filter(|(id, entry)| !id.trim().is_empty() && !entry.xsec_token.trim().is_empty())
        .collect();
    entries.sort_by(|a, b| b.1.updated_at_ms.cmp(&a.1.updated_at_ms).then_with(|| a.0.cmp(b.0)));
    entries.truncate(MAX_ENTRIES);
    let out_map: BTreeMap<String, TokenEntry> = entries
        .into_iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let payload = serde_json::to_string(&TokenIndexFile { notes: out_map })
        .map_err(|e| format!("序列化 token 索引失败: {e}"))?;
    let path = index_path(home_root);
    let tmp = path.with_file_name("xsec_index.json.tmp");
    std::fs::write(&tmp, payload).map_err(|e| format!("写 {} 失败: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("替换 {} 失败: {e}", path.display())
    })
}

/// 合并搜索结果里的非空 xsec_token 到索引并原子写回。
pub fn save_search_tokens(home_root: &Path, rows: &[SearchRow]) -> Result<(), String> {
    let now = crate::state::now_ms() as i64;
    let mut map = load_index(home_root);
    for (offset, row) in rows.iter().enumerate() {
        let id = row.id.trim();
        let token = row.share.trim();
        if id.is_empty() || token.is_empty() {
            continue;
        }
        map.insert(
            id.to_string(),
            TokenEntry {
                xsec_token: token.to_string(),
                source: INDEX_SOURCE.to_string(),
                updated_at_ms: now + offset as i64,
            },
        );
    }
    write_index(home_root, &map)
}

/// 记录单条已确认可用的 token（如 fetch --note 成功后），失败不影响调用方。
pub fn save_single_token(home_root: &Path, note_id: &str, token: &str) -> Result<(), String> {
    let id = note_id.trim();
    let token = token.trim();
    if id.is_empty() || token.is_empty() {
        return Ok(());
    }
    let row = SearchRow {
        id: id.to_string(),
        share: token.to_string(),
        title: String::new(),
        user: String::new(),
        r#type: String::new(),
        liked: 0,
        collected: 0,
        comments: 0,
        images: 0,
    };
    save_search_tokens(home_root, std::slice::from_ref(&row))
}

pub fn lookup_token(home_root: &Path, note_id: &str) -> Option<String> {
    let token = load_index(home_root).get(note_id)?.xsec_token.trim().to_string();
    if token.is_empty() { None } else { Some(token) }
}
