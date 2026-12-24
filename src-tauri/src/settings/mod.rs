pub mod types;

pub use types::*;

use crate::terabox::types::ApiEndpointConfig;
use tauri_plugin_store::StoreExt;

const STORE_FILE: &str = "settings.json";
const SETTINGS_KEY: &str = "app_settings";
const LEGACY_STORE_FILE: &str = "settings";
const LEGACY_CONFIG_KEY: &str = "config";

/// Loads unified `AppSettings` from Tauri plugin store, migrating legacy keys once if needed.
pub fn load_settings(handle: &tauri::AppHandle) -> AppSettings {
    let mut settings: Option<AppSettings> = None;

    if let Ok(store) = handle.store(STORE_FILE) {
        if let Some(value) = store.get(SETTINGS_KEY) {
            settings = serde_json::from_value(value).ok();
        }

        // One-time migration from legacy `settings` store (old Rust format)
        if settings.is_none() {
            if let Ok(legacy_store) = handle.store(LEGACY_STORE_FILE) {
                if let Some(value) = legacy_store.get(SETTINGS_KEY) {
                    settings = serde_json::from_value(value).ok();
                }
            }
        }

        let mut resolved = settings.unwrap_or_default();

        // One-time migration overlay from legacy camelCase `config` key written by old frontend
        if let Some(val) = store.get(LEGACY_CONFIG_KEY) {
            if settings_is_empty(&resolved.terabox_cookie) {
                if let Some(cookie) = val.get("teraboxCookie").and_then(|c| c.as_str()) {
                    let trimmed = cookie.trim();
                    if !trimmed.is_empty() {
                        resolved.terabox_cookie = Some(trimmed.to_string());
                    }
                }
            }
            if resolved.download_dir.is_empty() || resolved.download_dir == "downloads" {
                if let Some(dir) = val.get("downloadDir").and_then(|d| d.as_str()) {
                    let trimmed = dir.trim();
                    if !trimmed.is_empty() {
                        resolved.download_dir = trimmed.to_string();
                    }
                }
            }
            if let Some(concurrent) = val.get("maxConcurrent").and_then(|c| c.as_u64()) {
                if concurrent > 0 {
                    resolved.max_concurrent = concurrent as u32;
                }
            }
            if let Some(mode) = val.get("downloadMode").and_then(|m| m.as_i64()) {
                resolved.download_mode = mode as i32;
            }
            if let Some(preserve) = val.get("preserveFolderStructure").and_then(|p| p.as_bool()) {
                resolved.preserve_folder_structure = preserve;
            }
            if let Some(overall) = val
                .get("maxOverallDownloadLimitKbPerSec")
                .and_then(|v| v.as_u64())
            {
                if resolved.max_overall_download_limit_kb_per_sec == 0 && overall > 0 {
                    resolved.max_overall_download_limit_kb_per_sec = overall;
                }
            }
            if let Some(per_dl) = val.get("maxDownloadLimitKbPerSec").and_then(|v| v.as_u64()) {
                if resolved.max_download_limit_kb_per_sec == 0 && per_dl > 0 {
                    resolved.max_download_limit_kb_per_sec = per_dl;
                }
            }
            if resolved.api_endpoints.is_empty() {
                if let Some(eps_val) = val.get("apiEndpoints") {
                    if let Ok(eps) = serde_json::from_value::<Vec<ApiEndpointConfig>>(eps_val.clone())
                    {
                        resolved.api_endpoints = eps;
                    }
                }
            }
        }

        ensure_default_endpoint(&mut resolved);
        return resolved;
    }

    let mut fallback = AppSettings::default();
    ensure_default_endpoint(&mut fallback);
    fallback
}

/// Persists unified `AppSettings` to `settings.json` under the canonical `app_settings` key.
pub fn save_settings(handle: &tauri::AppHandle, settings: &AppSettings) -> Result<(), String> {
    let store = handle
        .store(STORE_FILE)
        .map_err(|e| format!("Failed to open settings store: {}", e))?;
    let value = serde_json::to_value(settings)
        .map_err(|e| format!("Failed to serialize settings: {}", e))?;
    store.set(SETTINGS_KEY, value);
    // Clear legacy camelCase duplicate once canonical key is written
    store.delete(LEGACY_CONFIG_KEY);
    store
        .save()
        .map_err(|e| format!("Failed to persist settings store: {}", e))?;
    Ok(())
}

fn settings_is_empty(opt: &Option<String>) -> bool {
    opt.as_deref().map(str::trim).unwrap_or("").is_empty()
}

fn ensure_default_endpoint(settings: &mut AppSettings) {
    // Prune defunct legacy default third-party endpoints whose domains no longer resolve
    settings.api_endpoints.retain(|ep| {
        !(ep.id == "default-ntm" && ep.url.contains("api-free.ntmterabox.me"))
            && !(ep.id == "default-fast" && ep.url.contains("terabox-api.saiyanprojects.com"))
    });

    let default_endpoints = default_api_endpoints();
    if !settings.api_endpoints.iter().any(|ep| {
        ep.id == "default-teralace" || ep.url.contains("teralace.secretrizqi.workers.dev")
    }) {
        if let Some(default_ep) = default_endpoints.into_iter().next() {
            settings.api_endpoints.insert(0, default_ep);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_has_consistent_concurrency_and_endpoints() {
        let s = AppSettings::default();
        assert_eq!(s.max_concurrent, 2);
        assert!(s.preserve_folder_structure);
        assert_eq!(s.api_endpoints.len(), 1);
        assert_eq!(s.api_endpoints[0].id, "default-teralace");
    }

    #[test]
    fn ensure_default_endpoint_prunes_dead_defaults_and_keeps_custom() {
        let mut s = AppSettings {
            api_endpoints: vec![
                ApiEndpointConfig {
                    id: "default-ntm".to_string(),
                    name: "NTM".to_string(),
                    url: "https://api-free.ntmterabox.me/".to_string(),
                    token: None,
                    enabled: true,
                },
                ApiEndpointConfig {
                    id: "default-fast".to_string(),
                    name: "Fast".to_string(),
                    url: "https://terabox-api.saiyanprojects.com/".to_string(),
                    token: None,
                    enabled: true,
                },
                ApiEndpointConfig {
                    id: "custom-1".to_string(),
                    name: "My Worker".to_string(),
                    url: "https://my.workers.dev/".to_string(),
                    token: None,
                    enabled: true,
                },
            ],
            ..Default::default()
        };
        ensure_default_endpoint(&mut s);
        let ids: Vec<&str> = s.api_endpoints.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, vec!["default-teralace", "custom-1"]);
    }

    #[test]
    fn deserializing_legacy_settings_ignores_removed_aria2_field() {
        let json = r#"{
            "download_dir": "D:\\DL",
            "max_connections": 8,
            "split_count": 8,
            "min_split_size": "1M",
            "user_agent": "UA",
            "auto_start_aria2": true,
            "theme": "dark",
            "max_overall_download_limit_kb_per_sec": 0,
            "max_download_limit_kb_per_sec": 0
        }"#;
        let parsed: AppSettings = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.download_dir, "D:\\DL");
        assert_eq!(parsed.max_concurrent, DEFAULT_MAX_CONCURRENT);
        assert_eq!(parsed.download_mode, 2);
        assert!(parsed.preserve_folder_structure);
    }
}
