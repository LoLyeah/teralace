use crate::terabox::helpers::{
    detect_file_type, json_value_to_bool, json_value_to_i64, json_value_to_string,
    DEFAULT_USER_AGENT,
};
use crate::terabox::load_balancer::InternalEndpoint;
use crate::terabox::types::{
    AbdulApiResponse, TeraboxFileInfo, TeraboxInfo, WorkerInfoResponse,
};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ACCEPT_LANGUAGE, CACHE_CONTROL, USER_AGENT};
use reqwest::Client;
use std::time::Duration;

pub fn default_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(DEFAULT_USER_AGENT));
    headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static("en-US,en;q=0.9,id;q=0.8"),
    );
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers
}

/// Fetch using an abdul97233 / ntmterabox / Teralace Cloudflare Worker compatible endpoint.
/// Preserves share metadata (`shareid`, `uk`, `sign`, `timestamp`, `surl`) for 403 auto-refetch.
pub async fn fetch_from_endpoint(
    client: &Client,
    endpoint: &InternalEndpoint,
    target_url: &str,
    fallback_surl: &str,
) -> Result<TeraboxInfo, String> {
    let req_url = endpoint.build_request_url(target_url);

    let resp = client
        .get(&req_url)
        .headers(default_headers())
        .send()
        .await
        .map_err(|e| format!("Network request failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP status {}", resp.status()));
    }

    let body_text = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read body: {}", e))?;

    let data: AbdulApiResponse = serde_json::from_str(&body_text)
        .map_err(|e| format!("Invalid JSON response: {}", e))?;

    let is_ok = data.ok.unwrap_or(false) || data.status.as_deref() == Some("success");
    if !is_ok {
        let msg = data
            .message
            .unwrap_or_else(|| "API returned ok=false".to_string());
        return Err(msg);
    }

    let files = data
        .files
        .ok_or_else(|| "Empty file list in API response".to_string())?;
    if files.is_empty() {
        return Err("No files found in share link".to_string());
    }

    if json_value_to_bool(data.has_more.as_ref()) == Some(true) {
        log::info!(
            "[LB] Endpoint '{}' reported additional pages beyond {} returned item(s) (total: {:?})",
            endpoint.name,
            files.len(),
            data.total
        );
    }

    let list: Vec<TeraboxFileInfo> = files
        .into_iter()
        .enumerate()
        .map(|(idx, f)| {
            let name = f
                .file_name
                .or(f.filename)
                .unwrap_or_else(|| format!("file_{}", idx + 1));
            let fs_id = json_value_to_string(f.fs_id.as_ref())
                .unwrap_or_else(|| (idx + 1).to_string());
            let size = json_value_to_i64(f.size.as_ref());
            let is_dir = json_value_to_bool(f.is_dir.as_ref()).unwrap_or(false);
            let direct_link = f.download_url.or(f.direct_link);
            let category = json_value_to_string(f.category.as_ref());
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
                size_formatted: f.size_readable,
                category,
                create_time: f.create_time,
                thumb: f.thumb,
                direct_link,
                path: f.path,
            }
        })
        .collect();

    let resolved_surl = data
        .surl
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            if fallback_surl.is_empty() {
                None
            } else {
                Some(fallback_surl.to_string())
            }
        });

    Ok(TeraboxInfo {
        ok: true,
        shareid: data.shareid.unwrap_or(0),
        uk: data.uk.unwrap_or(0),
        sign: data.sign.unwrap_or_default(),
        timestamp: data.timestamp.unwrap_or(0),
        list,
        error_message: None,
        resolved_by: Some(endpoint.name.clone()),
        surl: resolved_surl,
    })
}

/// Legacy Trauso Cloudflare Worker fallback.
pub async fn fetch_legacy_worker(client: &Client, surl: &str) -> Result<TeraboxInfo, String> {
    let worker_base = "https://terabox.hnn.workers.dev";
    let req_url = format!("{}/api/get-info-new?shorturl={}", worker_base, surl);

    let resp = client
        .get(&req_url)
        .headers(default_headers())
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("Worker status {}", resp.status()));
    }

    let data: WorkerInfoResponse = resp.json().await.map_err(|e| e.to_string())?;
    if !data.ok {
        return Err(data.message.unwrap_or_else(|| "Worker ok=false".to_string()));
    }

    let raw_list = data.list.unwrap_or_default();
    let files = raw_list
        .into_iter()
        .map(|item| {
            let is_dir = item.is_dir == "1";
            let size = if is_dir { None } else { item.size.parse().ok() };
            let file_type = if is_dir {
                "folder".to_string()
            } else {
                detect_file_type(&item.filename)
            };

            TeraboxFileInfo {
                is_dir,
                fs_id: item.fs_id,
                name: item.filename,
                file_type,
                size,
                size_formatted: None,
                category: item.category,
                create_time: item.create_time.and_then(|t| t.parse().ok()),
                thumb: None,
                direct_link: None,
                path: None,
            }
        })
        .collect();

    Ok(TeraboxInfo {
        ok: true,
        shareid: data.shareid.unwrap_or(0),
        uk: data.uk.unwrap_or(0),
        sign: data.sign.unwrap_or_default(),
        timestamp: data.timestamp.unwrap_or(0),
        list: files,
        error_message: None,
        resolved_by: Some("Worker Fallback".to_string()),
        surl: Some(surl.to_string()),
    })
}

/// Optional resolver via indexsubtitle when the user configures `INDEXSUBTITLE_API_KEY`
/// (environment variable or AppSettings). No third-party key is embedded in source code.
pub async fn fetch_indexsubtitle_direct(
    share_url: &str,
    fs_id: &str,
    api_key: &str,
) -> Result<String, String> {
    let trimmed_key = api_key.trim();
    if trimmed_key.is_empty() {
        return Err("indexsubtitle API key is not configured".to_string());
    }

    let base = "https://tbx.indexsubtitle.cc";
    let req_url = format!(
        "{}/api/file?url={}&fs_id={}&direct=1&key={}",
        base,
        urlencoding::encode(share_url),
        fs_id,
        urlencoding::encode(trimmed_key)
    );

    let no_redirect_client = Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;

    let resp = no_redirect_client
        .get(&req_url)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if resp.status().is_redirection() {
        if let Some(loc) = resp.headers().get("location") {
            if let Ok(loc_str) = loc.to_str() {
                if loc_str.starts_with("http") {
                    return Ok(loc_str.to_string());
                }
            }
        }
    }

    Err("No redirect location returned by indexsubtitle resolver".to_string())
}
