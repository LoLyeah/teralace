use crate::terabox::types::ApiEndpointConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_download_dir")]
    pub download_dir: String,
    #[serde(default = "default_download_mode")]
    pub download_mode: i32,
    #[serde(default = "default_max_connections")]
    pub max_connections: u32,
    #[serde(default = "default_split_count")]
    pub split_count: u32,
    #[serde(default = "default_min_split_size")]
    pub min_split_size: String,
    #[serde(default = "default_user_agent")]
    pub user_agent: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub max_overall_download_limit_kb_per_sec: u64,
    #[serde(default)]
    pub max_download_limit_kb_per_sec: u64,
    #[serde(default = "default_api_endpoints")]
    pub api_endpoints: Vec<ApiEndpointConfig>,
    #[serde(default)]
    pub terabox_cookie: Option<String>,
    #[serde(default = "default_concurrent")]
    pub max_concurrent: u32,
    #[serde(default = "default_true")]
    pub preserve_folder_structure: bool,
    #[serde(default)]
    pub indexsubtitle_api_key: Option<String>,
}

pub const DEFAULT_MAX_CONCURRENT: u32 = 2;

fn default_download_dir() -> String {
    #[cfg(target_os = "android")]
    {
        "/storage/emulated/0/Download/Teralace".to_string()
    }
    #[cfg(not(target_os = "android"))]
    {
        String::new()
    }
}

fn default_download_mode() -> i32 {
    2
}

fn default_max_connections() -> u32 {
    #[cfg(target_os = "android")]
    {
        4
    }
    #[cfg(not(target_os = "android"))]
    {
        8
    }
}

fn default_split_count() -> u32 {
    default_max_connections()
}

fn default_min_split_size() -> String {
    "1M".to_string()
}

fn default_user_agent() -> String {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36".to_string()
}

fn default_theme() -> String {
    "system".to_string()
}

fn default_concurrent() -> u32 {
    DEFAULT_MAX_CONCURRENT
}

fn default_true() -> bool {
    true
}

pub fn default_api_endpoints() -> Vec<ApiEndpointConfig> {
    vec![
        ApiEndpointConfig {
            id: "default-teralace".to_string(),
            name: "Teralace Cloudflare Resolver".to_string(),
            url: "https://teralace.secretrizqi.workers.dev/".to_string(),
            token: None,
            enabled: true,
        },
        ApiEndpointConfig {
            id: "default-ntm".to_string(),
            name: "NTM TeraBox API".to_string(),
            url: "https://api-free.ntmterabox.me/".to_string(),
            token: None,
            enabled: true,
        },
        ApiEndpointConfig {
            id: "default-fast".to_string(),
            name: "Fast Tera API".to_string(),
            url: "https://terabox-api.saiyanprojects.com/".to_string(),
            token: None,
            enabled: true,
        },
    ]
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            download_dir: default_download_dir(),
            download_mode: default_download_mode(),
            max_connections: default_max_connections(),
            split_count: default_split_count(),
            min_split_size: default_min_split_size(),
            user_agent: default_user_agent(),
            theme: default_theme(),
            max_overall_download_limit_kb_per_sec: 0,
            max_download_limit_kb_per_sec: 0,
            api_endpoints: default_api_endpoints(),
            terabox_cookie: None,
            max_concurrent: DEFAULT_MAX_CONCURRENT,
            preserve_folder_structure: true,
            indexsubtitle_api_key: None,
        }
    }
}
