use crate::terabox::helpers::{
    apply_cookie_header, extract_initial_state_json, extract_wap_files_and_meta, MOBILE_USER_AGENT,
};
use crate::terabox::share_api::paginate_remaining_files;
use crate::terabox::types::{TeraboxFileInfo, TeraboxInfo};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, USER_AGENT};
use reqwest::Client;

fn build_wap_headers(user_cookie: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(MOBILE_USER_AGENT));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
    );
    apply_cookie_header(&mut headers, user_cookie);
    headers
}

fn build_wap_url(clean_surl: &str, path: Option<&str>) -> String {
    if let Some(p) = path.filter(|s| !s.trim().is_empty()) {
        format!(
            "https://www.terabox.com/wap/share/filelist?surl={}&path={}",
            clean_surl,
            urlencoding::encode(p)
        )
    } else {
        format!(
            "https://www.terabox.com/wap/share/filelist?surl={}",
            clean_surl
        )
    }
}

/// Fetches file metadata & pre-signed direct download links (dlink) via TeraBox WAP sharing page.
pub async fn fetch_wap_direct(
    client: &Client,
    clean_surl: &str,
    path: Option<&str>,
    user_cookie: Option<&str>,
) -> Result<TeraboxInfo, String> {
    let wap_url = build_wap_url(clean_surl, path);
    let resp = client
        .get(&wap_url)
        .headers(build_wap_headers(user_cookie))
        .send()
        .await
        .map_err(|e| format!("WAP request failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("WAP HTTP {}", resp.status()));
    }

    let html = resp.text().await.map_err(|e| e.to_string())?;
    let state = extract_initial_state_json(&html)?;
    let (mut files, meta, files_total) = extract_wap_files_and_meta(&state)?;

    if files.is_empty() {
        return Err("WAP fileList is empty".to_string());
    }

    // TeraBox WAP SSR only renders the first 20 items in HTML.
    let should_paginate =
        files.len() >= 20 || files_total.map(|t| t as usize > files.len()).unwrap_or(false);
    if should_paginate {
        log::info!(
            "[WAP] files count {} (total: {:?}), fetching remaining files via pagination",
            files.len(),
            files_total
        );
        paginate_remaining_files(client, &mut files, clean_surl, user_cookie, path).await;
    }

    Ok(TeraboxInfo {
        ok: true,
        shareid: meta.shareid,
        uk: meta.uk,
        sign: meta.sign,
        timestamp: meta.timestamp,
        list: files,
        error_message: None,
        resolved_by: Some("Direct TeraBox WAP Scraper".to_string()),
        surl: Some(clean_surl.to_string()),
    })
}

/// Fetches files inside a subfolder of a shared link via WAP endpoint.
pub async fn fetch_wap_folder_contents(
    client: &Client,
    clean_surl: &str,
    folder_path: &str,
    user_cookie: Option<&str>,
) -> Result<Vec<TeraboxFileInfo>, String> {
    let folder_url = build_wap_url(clean_surl, Some(folder_path));
    let resp = client
        .get(&folder_url)
        .headers(build_wap_headers(user_cookie))
        .send()
        .await
        .map_err(|e| format!("WAP folder request failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("WAP folder HTTP {}", resp.status()));
    }

    let html = resp.text().await.map_err(|e| e.to_string())?;
    let state = extract_initial_state_json(&html)?;
    let (mut folder_files, _, files_total) = extract_wap_files_and_meta(&state)?;

    let should_paginate = folder_files.len() >= 20
        || files_total
            .map(|t| t as usize > folder_files.len())
            .unwrap_or(false);
    if should_paginate {
        log::info!(
            "[WAP folder] folder_files count {} (total: {:?}), fetching remaining files via pagination",
            folder_files.len(),
            files_total
        );
        paginate_remaining_files(
            client,
            &mut folder_files,
            clean_surl,
            user_cookie,
            Some(folder_path),
        )
        .await;
    }

    Ok(folder_files)
}
