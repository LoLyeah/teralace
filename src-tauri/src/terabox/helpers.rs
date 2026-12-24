use crate::terabox::types::{ShareMeta, TeraboxFileInfo};
use reqwest::header::{HeaderMap, HeaderValue, COOKIE};

pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";
pub const MOBILE_USER_AGENT: &str =
    "Mozilla/5.0 (iPhone; CPU iPhone OS 16_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1";
pub const TERABOX_CLIENT_USER_AGENT: &str = "netdisk;P2SP;2.2.60.2";

/// Normalizes a user-provided cookie value (raw `ndus` token or `k=v` header string).
pub fn format_cookie_header(cookie: &str) -> Option<String> {
    let trimmed = cookie.trim().trim_matches('"').trim_matches('\'').trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains('=') {
        Some(trimmed.to_string())
    } else {
        Some(format!("ndus={}", trimmed))
    }
}

/// Inserts a normalized `Cookie` header if `user_cookie` is present and valid.
pub fn apply_cookie_header(headers: &mut HeaderMap, user_cookie: Option<&str>) {
    if let Some(formatted) = user_cookie.and_then(format_cookie_header) {
        if let Ok(c_val) = HeaderValue::from_str(&formatted) {
            headers.insert(COOKIE, c_val);
        }
    }
}

pub fn json_value_to_string(v: Option<&serde_json::Value>) -> Option<String> {
    match v {
        Some(serde_json::Value::String(s)) => Some(s.clone()),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

pub fn json_value_to_i64(v: Option<&serde_json::Value>) -> Option<i64> {
    match v {
        Some(serde_json::Value::Number(n)) => n.as_i64(),
        Some(serde_json::Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

pub fn json_value_to_bool(v: Option<&serde_json::Value>) -> Option<bool> {
    match v {
        Some(serde_json::Value::Bool(b)) => Some(*b),
        Some(serde_json::Value::Number(n)) => Some(n.as_i64() == Some(1)),
        Some(serde_json::Value::String(s)) => Some(s == "1" || s.eq_ignore_ascii_case("true")),
        _ => None,
    }
}

/// Parses a single item from TeraBox's WAP `__INITIAL_STATE__` or `/share/list` JSON array.
pub fn parse_share_item(item: &serde_json::Value) -> TeraboxFileInfo {
    let name = item
        .get("server_filename")
        .and_then(|n| n.as_str())
        .unwrap_or("file")
        .to_string();
    let fs_id = json_value_to_string(item.get("fs_id")).unwrap_or_default();
    let size = json_value_to_i64(item.get("size"));
    let is_dir = json_value_to_bool(item.get("isdir")).unwrap_or(false);
    let direct_link = item
        .get("dlink")
        .and_then(|d| d.as_str())
        .map(|s| s.to_string());
    let thumb = item
        .get("thumbs")
        .and_then(|t| {
            t.get("url3")
                .or_else(|| t.get("url2"))
                .or_else(|| t.get("url1"))
        })
        .and_then(|u| u.as_str())
        .map(|s| s.to_string());
    let path = item
        .get("path")
        .and_then(|p| p.as_str())
        .map(|s| s.to_string());
    let category = json_value_to_string(item.get("category"));
    let create_time = json_value_to_i64(item.get("server_mtime"));

    let file_type = if is_dir {
        "folder".to_string()
    } else {
        detect_file_type(&name)
    };

    TeraboxFileInfo {
        is_dir,
        fs_id,
        name,
        file_type,
        size,
        size_formatted: None,
        category,
        create_time,
        thumb,
        direct_link,
        path,
    }
}

/// Extracts and parses the JSON object assigned to `window.__INITIAL_STATE__=` in WAP HTML.
pub fn extract_initial_state_json(html: &str) -> Result<serde_json::Value, String> {
    let marker = "window.__INITIAL_STATE__=";
    let start_idx = html
        .find(marker)
        .ok_or_else(|| "No __INITIAL_STATE__ found in WAP page".to_string())?;

    let slice = &html[start_idx + marker.len()..];
    let mut brace_count = 0i32;
    let mut in_string = false;
    let mut escape = false;
    let mut end_idx = None;

    for (i, ch) in slice.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if ch == '\\' {
            escape = true;
            continue;
        }
        if ch == '"' {
            in_string = !in_string;
            continue;
        }
        if !in_string {
            if ch == '{' {
                brace_count += 1;
            } else if ch == '}' {
                brace_count -= 1;
                if brace_count == 0 {
                    end_idx = Some(i + 1);
                    break;
                }
            }
        }
    }

    let end = end_idx.ok_or_else(|| "Unterminated JSON in __INITIAL_STATE__".to_string())?;
    serde_json::from_str(&slice[..end])
        .map_err(|e| format!("Failed to parse __INITIAL_STATE__ JSON: {}", e))
}

/// Extracts file entries, share metadata, and total count from parsed WAP state JSON.
pub fn extract_wap_files_and_meta(
    state: &serde_json::Value,
) -> Result<(Vec<TeraboxFileInfo>, ShareMeta, Option<i64>), String> {
    let file_list = state
        .get("share")
        .and_then(|s| s.get("fileList").or_else(|| s.get("list")))
        .and_then(|l| l.as_array())
        .ok_or_else(|| "No fileList in WAP share state".to_string())?;

    let files = file_list.iter().map(parse_share_item).collect();

    let find_val = |keys: &[&str]| -> Option<&serde_json::Value> {
        for key in keys {
            if let Some(v) = state.get("share").and_then(|s| {
                s.get("shareInfo")
                    .and_then(|si| si.get(*key))
                    .or_else(|| s.get(*key))
            }) {
                return Some(v);
            }
            if let Some(v) = state.get("shareInfo").and_then(|si| si.get(*key)) {
                return Some(v);
            }
            if let Some(v) = state.get(*key) {
                return Some(v);
            }
        }
        None
    };

    let shareid = json_value_to_i64(find_val(&["shareid", "share_id", "primaryid"])).unwrap_or(0);
    let uk = json_value_to_i64(find_val(&["uk", "share_uk"])).unwrap_or(0);
    let sign = find_val(&["sign", "share_sign"])
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
        .to_string();
    let timestamp = json_value_to_i64(find_val(&["timestamp", "ctime"])).unwrap_or(0);
    let files_total = json_value_to_i64(find_val(&["filesTotal", "total", "count"]));

    let meta = ShareMeta {
        shareid,
        uk,
        sign,
        timestamp,
        total: files_total.unwrap_or(0),
    };

    Ok((files, meta, files_total))
}

pub fn is_file_match(a: &TeraboxFileInfo, b: &TeraboxFileInfo) -> bool {
    if !a.fs_id.is_empty() && !b.fs_id.is_empty() {
        a.fs_id == b.fs_id
    } else {
        a.name == b.name && a.path == b.path && a.size == b.size
    }
}

pub fn merge_file_info(existing: &mut TeraboxFileInfo, item: &TeraboxFileInfo) {
    if existing.direct_link.is_none() && item.direct_link.is_some() {
        existing.direct_link = item.direct_link.clone();
    }
    if existing.thumb.is_none() && item.thumb.is_some() {
        existing.thumb = item.thumb.clone();
    }
    if existing.category.is_none() && item.category.is_some() {
        existing.category = item.category.clone();
    }
    if existing.create_time.is_none() && item.create_time.is_some() {
        existing.create_time = item.create_time;
    }
    if existing.path.is_none() && item.path.is_some() {
        existing.path = item.path.clone();
    }
}

pub fn detect_file_type(name: &str) -> String {
    let name_lower = name.to_lowercase();
    let video_exts = [
        ".mp4", ".mkv", ".mov", ".avi", ".flv", ".wmv", ".m4v", ".webm", ".ts",
    ];
    let audio_exts = [".mp3", ".wav", ".flac", ".aac", ".ogg", ".m4a"];
    let image_exts = [".jpg", ".jpeg", ".png", ".gif", ".webp", ".svg", ".bmp"];
    let archive_exts = [".zip", ".rar", ".7z", ".tar", ".gz", ".iso"];
    let doc_exts = [".pdf", ".docx", ".doc", ".xlsx", ".pptx", ".txt", ".epub"];

    if video_exts.iter().any(|ext| name_lower.ends_with(ext)) {
        "video".to_string()
    } else if audio_exts.iter().any(|ext| name_lower.ends_with(ext)) {
        "audio".to_string()
    } else if image_exts.iter().any(|ext| name_lower.ends_with(ext)) {
        "image".to_string()
    } else if archive_exts.iter().any(|ext| name_lower.ends_with(ext)) {
        "archive".to_string()
    } else if doc_exts.iter().any(|ext| name_lower.ends_with(ext)) {
        "document".to_string()
    } else {
        "file".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_cookie_header_handles_raw_and_full_cookie() {
        assert_eq!(format_cookie_header("  'abc123' "), Some("ndus=abc123".to_string()));
        assert_eq!(format_cookie_header("ndus=xyz; lang=en"), Some("ndus=xyz; lang=en".to_string()));
        assert_eq!(format_cookie_header("   "), None);
    }

    #[test]
    fn extract_initial_state_json_handles_braces_in_strings() {
        let html = r#"<script>window.__INITIAL_STATE__={"share":{"name":"a } b","fileList":[{"server_filename":"demo.mp4","fs_id":1,"size":"50","isdir":0}]},"shareid":99,"uk":7,"sign":"s","timestamp":123};</script>"#;
        let state = extract_initial_state_json(html).unwrap();
        let (files, meta, _) = extract_wap_files_and_meta(&state).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "demo.mp4");
        assert_eq!(files[0].size, Some(50));
        assert_eq!(meta.shareid, 99);
        assert_eq!(meta.uk, 7);
        assert_eq!(meta.sign, "s");
        assert_eq!(meta.timestamp, 123);
    }

    #[test]
    fn parse_share_item_detects_folders_and_file_types() {
        let dir = serde_json::json!({"server_filename": "Docs", "fs_id": "1", "isdir": "1"});
        assert!(parse_share_item(&dir).is_dir);
        assert_eq!(parse_share_item(&dir).file_type, "folder");

        let vid = serde_json::json!({"server_filename": "movie.MKV", "fs_id": 2, "isdir": 0, "size": 100});
        let parsed = parse_share_item(&vid);
        assert!(!parsed.is_dir);
        assert_eq!(parsed.fs_id, "2");
        assert_eq!(parsed.file_type, "video");
    }
}
