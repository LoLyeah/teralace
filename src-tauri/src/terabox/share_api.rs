use crate::terabox::helpers::{
    apply_cookie_header, is_file_match, json_value_to_bool, json_value_to_i64, merge_file_info,
    parse_share_item, DEFAULT_USER_AGENT, TERABOX_CLIENT_USER_AGENT,
};
use crate::terabox::types::{
    DownloadParams, ShareListPageResult, ShareMeta, TeraboxFileInfo, TeraboxInfo,
};
use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE, ORIGIN, REFERER, USER_AGENT};
use reqwest::Client;

const PAGE_SIZE: u32 = 100;
const MAX_PAGES: u32 = 100;

/// Paginates remaining files via `/share/list` and merges them into `files`, deduping by `fs_id`.
pub async fn paginate_remaining_files(
    client: &Client,
    files: &mut Vec<TeraboxFileInfo>,
    clean_surl: &str,
    user_cookie: Option<&str>,
    path: Option<&str>,
) {
    let mut page = 1;
    while page <= MAX_PAGES {
        match fetch_share_list_page_full(client, clean_surl, user_cookie, page, PAGE_SIZE, path)
            .await
        {
            Ok(res) => {
                let batch_len = res.files.len();
                if batch_len == 0 {
                    break;
                }

                let mut added = 0;
                for item in res.files {
                    if let Some(existing) = files.iter_mut().find(|f| is_file_match(f, &item)) {
                        merge_file_info(existing, &item);
                    } else {
                        files.push(item);
                        added += 1;
                    }
                }

                log::info!(
                    "[paginate_remaining_files] Page {} for surl '{}' path '{:?}': {} items ({} new). Total: {}",
                    page, clean_surl, path, batch_len, added, files.len()
                );

                if !res.has_more || batch_len < PAGE_SIZE as usize {
                    break;
                }
                if added == 0 {
                    log::warn!(
                        "[paginate_remaining_files] Page {} returned only duplicates for surl '{}'. Stopping pagination.",
                        page, clean_surl
                    );
                    break;
                }
                page += 1;
            }
            Err(err) => {
                log::warn!(
                    "[paginate_remaining_files] Page {} failed for surl '{}' path '{:?}': {}. Retaining {} files.",
                    page, clean_surl, path, err, files.len()
                );
                break;
            }
        }
    }

    if page > MAX_PAGES {
        log::warn!(
            "[paginate_remaining_files] Reached MAX_PAGES limit ({}) for surl '{}' path '{:?}'. Total files: {}",
            MAX_PAGES, clean_surl, path, files.len()
        );
    }
}

/// Fetches all files from `/share/list` for a directory, paginating until no more items.
pub async fn fetch_share_list_all(
    client: &Client,
    clean_surl: &str,
    user_cookie: Option<&str>,
    dir: Option<&str>,
) -> Result<TeraboxInfo, String> {
    let mut all_files: Vec<TeraboxFileInfo> = Vec::new();
    let mut meta_shareid = 0i64;
    let mut meta_uk = 0i64;
    let mut meta_sign = String::new();
    let mut meta_timestamp = 0i64;
    let mut page = 1;

    while page <= MAX_PAGES {
        match fetch_share_list_page_full(client, clean_surl, user_cookie, page, PAGE_SIZE, dir)
            .await
        {
            Ok(res) => {
                if meta_shareid == 0 && res.shareid != 0 {
                    meta_shareid = res.shareid;
                }
                if meta_uk == 0 && res.uk != 0 {
                    meta_uk = res.uk;
                }
                if meta_sign.is_empty() && !res.sign.is_empty() {
                    meta_sign = res.sign;
                }
                if meta_timestamp == 0 && res.timestamp != 0 {
                    meta_timestamp = res.timestamp;
                }

                let batch_len = res.files.len();
                let mut added = 0;
                for item in res.files {
                    if let Some(existing) = all_files.iter_mut().find(|f| is_file_match(f, &item)) {
                        merge_file_info(existing, &item);
                    } else {
                        all_files.push(item);
                        added += 1;
                    }
                }

                log::info!(
                    "[fetch_share_list_all] Page {} for surl '{}' dir '{:?}': {} items ({} new). Total: {}",
                    page, clean_surl, dir, batch_len, added, all_files.len()
                );

                if batch_len == 0 || !res.has_more || batch_len < PAGE_SIZE as usize {
                    break;
                }
                if added == 0 {
                    log::warn!(
                        "[fetch_share_list_all] Page {} returned only duplicates for surl '{}'. Breaking pagination loop.",
                        page, clean_surl
                    );
                    break;
                }
                page += 1;
            }
            Err(err) => {
                if page == 1 {
                    return Err(err);
                }
                log::warn!(
                    "[fetch_share_list_all] Failed on page {} for surl '{}' dir '{:?}': {}. Returning {} partial files.",
                    page, clean_surl, dir, err, all_files.len()
                );
                break;
            }
        }
    }

    if page > MAX_PAGES {
        log::warn!(
            "[fetch_share_list_all] Reached MAX_PAGES limit ({}) for surl '{}' dir '{:?}'. Total files: {}",
            MAX_PAGES, clean_surl, dir, all_files.len()
        );
    }

    Ok(TeraboxInfo {
        ok: true,
        shareid: meta_shareid,
        uk: meta_uk,
        sign: meta_sign,
        timestamp: meta_timestamp,
        list: all_files,
        error_message: None,
        resolved_by: Some("Direct TeraBox Scraper".to_string()),
        surl: Some(clean_surl.to_string()),
    })
}

/// Fetches a specific page of files and share metadata from TeraBox's `/share/list` API.
pub async fn fetch_share_list_page_full(
    client: &Client,
    clean_surl: &str,
    user_cookie: Option<&str>,
    page: u32,
    num: u32,
    dir: Option<&str>,
) -> Result<ShareListPageResult, String> {
    let hosts = ["www.terabox.com", "www.terabox.app", "1024tera.com"];
    let mut last_err = String::new();

    let dir_param = if let Some(d) = dir.filter(|s| !s.trim().is_empty() && s.trim() != "/") {
        format!("&dir={}", urlencoding::encode(d))
    } else {
        "&root=1".to_string()
    };

    for host in &hosts {
        let api_url = format!(
            "https://{}/share/list?app_id=250528&shorturl={}{}&page={}&num={}",
            host, clean_surl, dir_param, page, num
        );

        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(TERABOX_CLIENT_USER_AGENT));
        if let Ok(r) = HeaderValue::from_str(&format!("https://{}/", host)) {
            headers.insert(REFERER, r);
        }
        if let Ok(o) = HeaderValue::from_str(&format!("https://{}", host)) {
            headers.insert(ORIGIN, o);
        }
        apply_cookie_header(&mut headers, user_cookie);

        match client.get(&api_url).headers(headers).send().await {
            Ok(resp) => {
                if resp.status().is_success() {
                    if let Ok(text) = resp.text().await {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                            if v.get("errno").and_then(|e| e.as_i64()) == Some(0) {
                                let files: Vec<TeraboxFileInfo> = v
                                    .get("list")
                                    .and_then(|l| l.as_array())
                                    .map(|arr| arr.iter().map(parse_share_item).collect())
                                    .unwrap_or_default();

                                let has_more_effective = json_value_to_bool(v.get("has_more"))
                                    .unwrap_or(files.len() >= num as usize);
                                let shareid = json_value_to_i64(
                                    v.get("shareid")
                                        .or_else(|| v.get("share_id"))
                                        .or_else(|| v.get("primaryid")),
                                )
                                .unwrap_or(0);
                                let uk = json_value_to_i64(
                                    v.get("uk").or_else(|| v.get("share_uk")),
                                )
                                .unwrap_or(0);
                                let sign = v
                                    .get("sign")
                                    .or_else(|| v.get("share_sign"))
                                    .and_then(|s| s.as_str())
                                    .unwrap_or_default()
                                    .to_string();
                                let timestamp = json_value_to_i64(
                                    v.get("timestamp").or_else(|| v.get("ctime")),
                                )
                                .unwrap_or(0);
                                let total = json_value_to_i64(v.get("total")).unwrap_or(0);

                                return Ok(ShareListPageResult {
                                    files,
                                    has_more: has_more_effective,
                                    shareid,
                                    uk,
                                    sign,
                                    timestamp,
                                    total,
                                });
                            }
                            last_err = format!("errno {:?}", v.get("errno"));
                        }
                    }
                }
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }

    Err(format!("fetch_share_list_paged failed: {}", last_err))
}

/// Fetches share metadata (`shareid`, `uk`, `sign`, `timestamp`) via `/share/list`.
pub async fn fetch_share_meta(
    client: &Client,
    clean_surl: &str,
    user_cookie: Option<&str>,
) -> Result<ShareMeta, String> {
    let hosts = ["www.terabox.app", "www.terabox.com", "1024tera.com"];
    for host in &hosts {
        let api_url = format!(
            "https://{}/share/list?app_id=250528&shorturl={}&root=1&page=1&num=1",
            host, clean_surl
        );

        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(DEFAULT_USER_AGENT));
        if let Ok(r) = HeaderValue::from_str(&format!("https://{}/", host)) {
            headers.insert(REFERER, r);
        }
        if let Ok(o) = HeaderValue::from_str(&format!("https://{}", host)) {
            headers.insert(ORIGIN, o);
        }
        apply_cookie_header(&mut headers, user_cookie);

        if let Ok(resp) = client.get(&api_url).headers(headers).send().await {
            if resp.status().is_success() {
                if let Ok(text) = resp.text().await {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                        if v.get("errno").and_then(|e| e.as_i64()) == Some(0) {
                            let shareid = json_value_to_i64(
                                v.get("shareid").or_else(|| v.get("share_id")),
                            )
                            .unwrap_or(0);
                            let uk = json_value_to_i64(v.get("uk")).unwrap_or(0);
                            let sign = v
                                .get("sign")
                                .and_then(|s| s.as_str())
                                .unwrap_or_default()
                                .to_string();
                            let timestamp = json_value_to_i64(v.get("timestamp")).unwrap_or(0);
                            let total = json_value_to_i64(v.get("total")).unwrap_or(0);

                            if shareid != 0 && !sign.is_empty() {
                                return Ok(ShareMeta {
                                    shareid,
                                    uk,
                                    sign,
                                    timestamp,
                                    total,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    Err("Failed to resolve share metadata".to_string())
}

/// Requests a direct download link via TeraBox's `sharedownload` API.
pub async fn fetch_direct_sharedownload(
    client: &Client,
    params: &DownloadParams,
    user_cookie: Option<&str>,
) -> Result<String, String> {
    let post_data_signed = format!(
        "encrypt=0&extra=%7B%22sekey%22%3A%22%22%7D&fid_list=%5B{}%5D&fs_ids=%5B{}%5D&primaryid={}&shareid={}&uk={}&sign={}&timestamp={}&product=share&type=nolimit",
        params.fs_id, params.fs_id, params.shareid, params.shareid, params.uk, params.sign, params.timestamp
    );
    let post_data_1 = format!(
        "encrypt=0&extra=%7B%22sekey%22%3A%22%22%7D&fid_list=%5B{}%5D&primaryid={}&uk={}&product=share&type=nolimit",
        params.fs_id, params.shareid, params.uk
    );
    let post_data_2 = format!(
        "shareid={}&uk={}&sign={}&timestamp={}&primaryid={}&fs_ids=%5B{}%5D",
        params.shareid, params.uk, params.sign, params.timestamp, params.shareid, params.fs_id
    );
    let post_data_3 = format!(
        "encrypt=0&extra=%7B%22sekey%22%3A%22%22%7D&fid_list=%5B{}%5D&fs_ids=%5B{}%5D&primaryid={}&shareid={}&uk={}&product=share&type=nolimit",
        params.fs_id, params.fs_id, params.shareid, params.shareid, params.uk
    );

    let endpoints = [
        ("dm.terabox.com", "https://dm.terabox.com/"),
        ("www.terabox.app", "https://www.terabox.app/"),
        ("www.terabox.com", "https://www.terabox.com/"),
        ("www.1024tera.com", "https://www.1024tera.com/"),
        ("www.nephobox.com", "https://www.nephobox.com/"),
    ];

    for (host, referer) in &endpoints {
        let api_urls = [
            format!(
                "https://{}/api/sharedownload?app_id=250528&web=1&channel=dubox&clienttype=0&sign={}&timestamp={}",
                host, params.sign, params.timestamp
            ),
            format!(
                "https://{}/share/download?app_id=250528&web=1&channel=dubox&clienttype=0&jsToken=",
                host
            ),
        ];

        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(TERABOX_CLIENT_USER_AGENT));
        if let Ok(r) = HeaderValue::from_str(referer) {
            headers.insert(REFERER, r);
        }
        if let Ok(o) = HeaderValue::from_str(&referer[..referer.len() - 1]) {
            headers.insert(ORIGIN, o);
        }
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
        apply_cookie_header(&mut headers, user_cookie);

        for url in &api_urls {
            for body in [&post_data_signed, &post_data_3, &post_data_1, &post_data_2] {
                if let Ok(resp) = client
                    .post(url)
                    .headers(headers.clone())
                    .body(body.clone())
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(text) = resp.text().await {
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                                if v.get("errno").and_then(|e| e.as_i64()) == Some(0) {
                                    if let Some(dlink) = v
                                        .get("list")
                                        .and_then(|l| l.as_array())
                                        .and_then(|arr| arr.first())
                                        .and_then(|item| item.get("dlink"))
                                        .and_then(|d| d.as_str())
                                    {
                                        if !dlink.is_empty() {
                                            log::info!(
                                                "[sharedownload] Successfully resolved dlink via {}",
                                                host
                                            );
                                            return Ok(dlink.to_string());
                                        }
                                    }
                                } else {
                                    log::debug!(
                                        "[sharedownload] {} returned errno: {:?}",
                                        host,
                                        v.get("errno")
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Err("Failed to resolve direct download link via TeraBox API".to_string())
}

/// Fetches direct media stream URL for video files via `/share/streaming`.
#[allow(dead_code)]
pub async fn fetch_share_streaming(
    client: &Client,
    params: &DownloadParams,
    user_cookie: Option<&str>,
) -> Result<String, String> {
    let stream_url = format!(
        "https://www.terabox.app/share/streaming?app_id=250528&web=1&channel=dubox&clienttype=0&fid={}&shareid={}&uk={}&sign={}&timestamp={}&type=M3U8_AUTO_480",
        params.fs_id, params.shareid, params.uk, params.sign, params.timestamp
    );

    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(DEFAULT_USER_AGENT));
    headers.insert(REFERER, HeaderValue::from_static("https://www.terabox.app/"));
    apply_cookie_header(&mut headers, user_cookie);

    let resp = client
        .get(&stream_url)
        .headers(headers)
        .send()
        .await
        .map_err(|e| format!("Streaming request failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("Streaming HTTP status {}", resp.status()));
    }

    let body = resp.text().await.map_err(|e| e.to_string())?;
    if body.contains("#EXTM3U") {
        for line in body.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                log::info!(
                    "[fetch_share_streaming] Extracted direct stream segment URL for fs_id={}",
                    params.fs_id
                );
                return Ok(trimmed.to_string());
            }
        }
    }

    Err("No playable media stream found in playlist".to_string())
}
