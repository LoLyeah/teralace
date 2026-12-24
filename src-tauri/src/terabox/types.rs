use serde::{Deserialize, Serialize};

/// Computed file info returned to frontend
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeraboxFileInfo {
    pub is_dir: bool,
    pub fs_id: String,
    pub name: String,
    pub file_type: String,
    pub size: Option<i64>,
    pub size_formatted: Option<String>,
    pub category: Option<String>,
    pub create_time: Option<i64>,
    pub thumb: Option<String>,
    /// Direct download link if provided directly by the fetch API
    pub direct_link: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeraboxInfo {
    pub ok: bool,
    pub shareid: i64,
    pub uk: i64,
    pub sign: String,
    pub timestamp: i64,
    #[serde(default)]
    pub list: Vec<TeraboxFileInfo>,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default)]
    pub resolved_by: Option<String>,
    #[serde(default)]
    pub surl: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadParams {
    pub shareid: i64,
    pub uk: i64,
    pub sign: String,
    pub timestamp: i64,
    pub fs_id: String,
    #[serde(default = "default_mode")]
    pub mode: i32, // 1 for Server 1, 2 for Server 2
    pub direct_link: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub surl: Option<String>,
}

fn default_mode() -> i32 {
    2
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadLink {
    pub ok: bool,
    pub download_link: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareMeta {
    pub shareid: i64,
    pub uk: i64,
    pub sign: String,
    pub timestamp: i64,
    pub total: i64,
}

#[derive(Debug, Clone)]
pub struct ShareListPageResult {
    pub files: Vec<TeraboxFileInfo>,
    pub has_more: bool,
    pub shareid: i64,
    pub uk: i64,
    pub sign: String,
    pub timestamp: i64,
    #[allow(dead_code)]
    pub total: i64,
}

/// Endpoint configuration model for storage and frontend IPC
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiEndpointConfig {
    pub id: String,
    pub name: String,
    pub url: String,
    pub token: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// Health stats returned to frontend for monitoring
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointHealthInfo {
    pub id: String,
    pub name: String,
    pub healthy: bool,
    #[serde(default)]
    pub is_offline: bool,
    #[serde(default)]
    pub last_error: Option<String>,
    pub success_count: u64,
    pub failure_count: u64,
    pub total_requests: u64,
    pub success_rate: String,
    pub avg_latency_ms: u64,
    pub circuit_open: bool,
    pub circuit_remaining_s: u64,
}

// ============ API Response Formats ============

/// abdul97233 / ntmterabox / Teralace Cloudflare Worker compatible API response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbdulApiResponse {
    pub ok: Option<bool>,
    pub status: Option<String>,
    #[serde(default, alias = "share_id", alias = "primaryid", deserialize_with = "deserialize_opt_i64")]
    pub shareid: Option<i64>,
    #[serde(default, alias = "share_uk", deserialize_with = "deserialize_opt_i64")]
    pub uk: Option<i64>,
    #[serde(default, alias = "share_sign")]
    pub sign: Option<String>,
    #[serde(default, alias = "ctime", deserialize_with = "deserialize_opt_i64")]
    pub timestamp: Option<i64>,
    #[serde(default)]
    pub surl: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_i64")]
    pub total: Option<i64>,
    #[serde(default)]
    pub has_more: Option<serde_json::Value>,
    pub files: Option<Vec<AbdulFileItem>>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbdulFileItem {
    pub filename: Option<String>,
    pub file_name: Option<String>,
    pub size: Option<serde_json::Value>,
    pub size_readable: Option<String>,
    pub download_url: Option<String>,
    pub direct_link: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    pub thumb: Option<String>,
    pub fs_id: Option<serde_json::Value>,
    pub is_dir: Option<serde_json::Value>,
    #[serde(default)]
    pub category: Option<serde_json::Value>,
    #[serde(default, deserialize_with = "deserialize_opt_i64")]
    pub create_time: Option<i64>,
}

/// Legacy Trauso Worker Response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerInfoResponse {
    pub ok: bool,
    pub shareid: Option<i64>,
    pub uk: Option<i64>,
    pub sign: Option<String>,
    pub timestamp: Option<i64>,
    pub list: Option<Vec<WorkerFileItem>>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerFileItem {
    pub category: Option<String>,
    #[serde(deserialize_with = "deserialize_string_or_number")]
    pub fs_id: String,
    #[serde(deserialize_with = "deserialize_string_or_number")]
    pub is_dir: String,
    #[serde(deserialize_with = "deserialize_string_or_number")]
    pub size: String,
    pub filename: String,
    pub create_time: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerDownloadResponse {
    pub ok: bool,
    pub retry: Option<bool>,
    #[serde(rename = "downloadLink")]
    pub download_link: Option<String>,
    pub message: Option<String>,
}

pub fn deserialize_string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    match v {
        serde_json::Value::String(s) => Ok(s),
        serde_json::Value::Number(n) => Ok(n.to_string()),
        _ => Err(serde::de::Error::custom("Expected string or number")),
    }
}

pub fn deserialize_opt_i64<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let opt = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match opt {
        Some(serde_json::Value::Number(n)) => n.as_i64(),
        Some(serde_json::Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abdul_response_preserves_share_metadata_as_numbers_and_strings() {
        let json = r#"{
            "ok": true,
            "shareid": "123456",
            "uk": 789012,
            "sign": "abcDEF",
            "timestamp": "1700000001",
            "surl": "1XYZ",
            "total": 2,
            "has_more": true,
            "files": [
                {
                    "fs_id": 42,
                    "file_name": "demo.mp4",
                    "size": "1024",
                    "is_dir": false,
                    "category": 1,
                    "create_time": "1700000000"
                }
            ]
        }"#;
        let parsed: AbdulApiResponse = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.shareid, Some(123456));
        assert_eq!(parsed.uk, Some(789012));
        assert_eq!(parsed.sign.as_deref(), Some("abcDEF"));
        assert_eq!(parsed.timestamp, Some(1700000001));
        assert_eq!(parsed.surl.as_deref(), Some("1XYZ"));
        assert_eq!(parsed.total, Some(2));
        let file = &parsed.files.unwrap()[0];
        assert_eq!(file.create_time, Some(1700000000));
    }
}
