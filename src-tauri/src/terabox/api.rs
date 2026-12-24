use crate::terabox::helpers::{
    apply_cookie_header, detect_file_type, is_file_match, merge_file_info, DEFAULT_USER_AGENT,
    TERABOX_CLIENT_USER_AGENT,
};
use crate::terabox::load_balancer::LoadBalancer;
use crate::terabox::normalizer::{extract_surl, extract_url_path_param, normalize_terabox_url};
use crate::terabox::resolver::{
    fetch_from_endpoint, fetch_indexsubtitle_direct, fetch_legacy_worker,
};
use crate::terabox::share_api::{
    fetch_direct_sharedownload, fetch_share_list_all, fetch_share_meta,
};
use crate::terabox::types::*;
use crate::terabox::wap::{fetch_wap_direct, fetch_wap_folder_contents};
use reqwest::header::{RANGE, USER_AGENT};
use reqwest::Client;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct TeraboxApi {
    client: Client,
    pub balancer: Arc<LoadBalancer>,
}

impl TeraboxApi {
    pub fn new(initial_endpoints: &[ApiEndpointConfig]) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .gzip(true)
            .deflate(true)
            .build()
            .expect("Failed to build HTTP client");

        let balancer = Arc::new(LoadBalancer::new(initial_endpoints));
        Self { client, balancer }
    }

    /// Actively ping all configured endpoints to evaluate reachability.
    pub async fn ping_endpoints(&self) -> Vec<EndpointHealthInfo> {
        self.balancer.ping_all_endpoints(&self.client).await
    }

    /// Probe a caller-supplied list of endpoints without overwriting saved balancer state.
    pub async fn probe_endpoints(&self, configs: &[ApiEndpointConfig]) -> Vec<EndpointHealthInfo> {
        self.balancer
            .probe_endpoints_list(&self.client, configs)
            .await
    }

    /// Fetches file information for any TeraBox link.
    pub async fn get_info(
        &self,
        raw_url: &str,
        user_cookie: Option<&str>,
    ) -> Result<TeraboxInfo, String> {
        let (canonical_url, surl) = normalize_terabox_url(raw_url).ok_or_else(|| {
            "Invalid TeraBox URL format. Please paste a valid TeraBox share link.".to_string()
        })?;

        let mut errors: Vec<String> = Vec::new();

        // 1. Try Load-Balanced API Endpoints
        let max_attempts = 3;
        for attempt in 1..=max_attempts {
            if let Some(endpoint) = self.balancer.next_endpoint().await {
                let start_time = Instant::now();
                match fetch_from_endpoint(&self.client, &endpoint, &canonical_url, &surl).await {
                    Ok(info) => {
                        let latency = start_time.elapsed().as_millis() as u64;
                        self.balancer.report_success(&endpoint.id, latency).await;
                        log::info!(
                            "[LB] Succeeded with endpoint '{}' in {}ms (surl: {:?}, has_share_meta: {})",
                            endpoint.name,
                            latency,
                            info.surl,
                            info.shareid != 0 && !info.sign.is_empty()
                        );
                        return Ok(info);
                    }
                    Err(err) => {
                        self.balancer.report_failure(&endpoint.id).await;
                        log::warn!(
                            "[LB] Attempt {} failed on '{}': {}",
                            attempt,
                            endpoint.name,
                            err
                        );
                        errors.push(format!("{}: {}", endpoint.name, err));
                    }
                }
            } else {
                break;
            }
        }

        // 2. Fallback: Direct Scraping with Client Session & Optional Cookie
        let path_param = extract_url_path_param(raw_url);
        if let Some(ref p) = path_param {
            log::info!("[Fetch] Detected subfolder path in URL: {}", p);
        }
        log::info!(
            "[Fetch] Trying Direct TeraBox Scraper Fallback for surl: {}",
            surl
        );
        match self
            .fetch_direct_terabox(&surl, path_param.as_deref(), user_cookie)
            .await
        {
            Ok(info) => return Ok(info),
            Err(direct_err) => errors.push(format!("Direct scraper: {}", direct_err)),
        }

        // 3. Fallback: Legacy Trauso Worker if available
        match fetch_legacy_worker(&self.client, &surl).await {
            Ok(info) => return Ok(info),
            Err(legacy_err) => errors.push(format!("Legacy worker: {}", legacy_err)),
        }

        Err(format!(
            "Failed to fetch TeraBox link. All resolvers failed:\n• {}",
            errors.join("\n• ")
        ))
    }

    async fn fetch_direct_terabox(
        &self,
        surl: &str,
        path: Option<&str>,
        user_cookie: Option<&str>,
    ) -> Result<TeraboxInfo, String> {
        if surl.is_empty() {
            return Err("No surl available for direct extraction".to_string());
        }

        let clean_surl = surl.trim_start_matches('1');

        // 1. Try WAP Direct Scraper first (extracts pre-signed dlink URLs)
        let wap_res = fetch_wap_direct(&self.client, clean_surl, path, user_cookie).await;
        if let Ok(mut info) = wap_res {
            Self::enrich_share_meta(&self.client, &mut info, clean_surl, user_cookie).await;
            log::info!(
                "[Fetch] WAP Direct Scraper succeeded with {} files (shareid: {}, has_sign: {})",
                info.list.len(),
                info.shareid,
                !info.sign.is_empty()
            );
            return Ok(info);
        }

        // 2. Fallback to desktop paginated /share/list API
        log::info!(
            "[Fetch] WAP Direct Scraper failed ({:?}), trying paginated /share/list fallback",
            wap_res.as_ref().err()
        );
        let mut info = fetch_share_list_all(&self.client, clean_surl, user_cookie, path).await?;
        Self::enrich_share_meta(&self.client, &mut info, clean_surl, user_cookie).await;
        Ok(info)
    }

    async fn enrich_share_meta(
        client: &Client,
        info: &mut TeraboxInfo,
        clean_surl: &str,
        user_cookie: Option<&str>,
    ) {
        if info.sign.is_empty() || info.shareid == 0 || info.timestamp == 0 {
            if let Ok(meta) = fetch_share_meta(client, clean_surl, user_cookie).await {
                info.shareid = meta.shareid;
                info.uk = meta.uk;
                info.sign = meta.sign;
                info.timestamp = meta.timestamp;
            }
        }
    }

    /// Fetches contents of a specific folder inside a share link.
    pub async fn get_folder_contents(
        &self,
        raw_url_or_surl: &str,
        folder_path: &str,
        user_cookie: Option<&str>,
    ) -> Result<Vec<TeraboxFileInfo>, String> {
        let surl = extract_surl(raw_url_or_surl);
        let clean_surl = surl.trim_start_matches('1');

        log::info!(
            "[get_folder_contents] Fetching folder '{}' for surl: {}",
            folder_path,
            clean_surl
        );

        let mut files = match fetch_share_list_all(
            &self.client,
            clean_surl,
            user_cookie,
            Some(folder_path),
        )
        .await
        {
            Ok(info) if !info.list.is_empty() => info.list,
            Ok(info) => {
                log::info!(
                    "[get_folder_contents] /share/list returned empty, trying WAP fallback"
                );
                match fetch_wap_folder_contents(&self.client, clean_surl, folder_path, user_cookie)
                    .await
                {
                    Ok(wap_files) if !wap_files.is_empty() => wap_files,
                    _ => info.list,
                }
            }
            Err(e) => {
                log::warn!(
                    "[get_folder_contents] /share/list failed: {}, trying WAP fallback",
                    e
                );
                fetch_wap_folder_contents(&self.client, clean_surl, folder_path, user_cookie)
                    .await?
            }
        };

        let base = folder_path.trim_end_matches('/');
        for item in &mut files {
            if item.path.is_none() {
                item.path = Some(format!("{}/{}", base, item.name));
            }
        }

        Ok(files)
    }

    /// Recursively collects all files inside a folder up to a maximum depth.
    pub async fn get_folder_files_recursive(
        &self,
        raw_url_or_surl: &str,
        folder_path: &str,
        user_cookie: Option<&str>,
    ) -> Result<Vec<TeraboxFileInfo>, String> {
        let mut all_files = Vec::new();
        let mut queue = VecDeque::new();
        queue.push_back((folder_path.to_string(), 0usize));

        let max_depth = 5;
        let mut visited = HashSet::new();

        while let Some((current_dir, depth)) = queue.pop_front() {
            if !visited.insert(current_dir.clone()) {
                continue;
            }

            match self
                .get_folder_contents(raw_url_or_surl, &current_dir, user_cookie)
                .await
            {
                Ok(items) => {
                    for mut item in items {
                        if item.is_dir {
                            if depth < max_depth {
                                let sub_path = item.path.clone().unwrap_or_else(|| {
                                    let base = current_dir.trim_end_matches('/');
                                    format!("{}/{}", base, item.name)
                                });
                                queue.push_back((sub_path, depth + 1));
                            }
                        } else {
                            if item.path.is_none() {
                                let base = current_dir.trim_end_matches('/');
                                item.path = Some(format!("{}/{}", base, item.name));
                            }
                            all_files.push(item);
                        }
                    }
                }
                Err(e) => {
                    log::warn!(
                        "[get_folder_files_recursive] Failed to read dir '{}': {}",
                        current_dir,
                        e
                    );
                }
            }
        }

        Ok(all_files)
    }

    /// Resolves the final direct download link for a file.
    pub async fn get_download_link(
        &self,
        mut params: DownloadParams,
        user_cookie: Option<&str>,
        indexsubtitle_api_key: Option<&str>,
    ) -> Result<DownloadLink, String> {
        // If share metadata is missing, enrich it using surl
        if (params.shareid == 0 || params.sign.is_empty() || params.timestamp == 0)
            && params.surl.is_some()
        {
            if let Some(ref surl) = params.surl {
                let clean_surl = surl.trim_start_matches('1');
                if let Ok(meta) = fetch_share_meta(&self.client, clean_surl, user_cookie).await {
                    params.shareid = meta.shareid;
                    params.uk = meta.uk;
                    params.sign = meta.sign;
                    params.timestamp = meta.timestamp;
                }
            }
        }

        let has_share_meta = params.shareid != 0
            && params.uk != 0
            && !params.sign.is_empty()
            && params.timestamp != 0;

        // 1. Direct sharedownload API
        if has_share_meta {
            log::info!(
                "[get_download_link] Attempting direct sharedownload API for fs_id={}",
                params.fs_id
            );
            if let Ok(dl) = fetch_direct_sharedownload(&self.client, &params, user_cookie).await {
                let mut is_usable = true;
                let mut probe_headers = reqwest::header::HeaderMap::new();
                apply_cookie_header(&mut probe_headers, user_cookie);

                if let Ok(probe_resp) = self
                    .client
                    .get(&dl)
                    .headers(probe_headers)
                    .header(RANGE, "bytes=0-0")
                    .header(USER_AGENT, TERABOX_CLIENT_USER_AGENT)
                    .timeout(Duration::from_millis(5000))
                    .send()
                    .await
                {
                    if probe_resp.status() == reqwest::StatusCode::FORBIDDEN {
                        log::warn!(
                            "[get_download_link] Direct dlink rejected with 403 Forbidden by CDN (session expired or missing)."
                        );
                        is_usable = false;
                    }
                }

                if is_usable {
                    return Ok(DownloadLink {
                        ok: true,
                        download_link: Some(dl),
                        error_message: None,
                    });
                }
            }
        }

        // 2. Optional indexsubtitle resolver (only if API key is configured via settings or env var)
        let configured_key = indexsubtitle_api_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| std::env::var("INDEXSUBTITLE_API_KEY").ok().filter(|s| !s.trim().is_empty()));

        if let (Some(ref surl), Some(ref api_key)) = (&params.surl, &configured_key) {
            let share_url = format!(
                "https://www.terabox.app/sharing/link?surl={}",
                surl.trim_start_matches('1')
            );
            log::info!(
                "[get_download_link] Trying indexsubtitle resolver for fs_id={}",
                params.fs_id
            );
            if let Ok(loc) = fetch_indexsubtitle_direct(&share_url, &params.fs_id, api_key).await {
                if let Ok(p_res) = self
                    .client
                    .get(&loc)
                    .header(RANGE, "bytes=0-100")
                    .header(USER_AGENT, DEFAULT_USER_AGENT)
                    .timeout(Duration::from_millis(3000))
                    .send()
                    .await
                {
                    let st = p_res.status().as_u16();
                    if st == 200 || st == 206 {
                        log::info!(
                            "[get_download_link] Succeeded with indexsubtitle resolver (HTTP {})",
                            st
                        );
                        return Ok(DownloadLink {
                            ok: true,
                            download_link: Some(loc),
                            error_message: None,
                        });
                    }
                    log::warn!(
                        "[get_download_link] Indexsubtitle link probe failed with HTTP {}",
                        st
                    );
                }
            }
        } else if configured_key.is_none() {
            log::debug!("[get_download_link] Skipping optional indexsubtitle resolver (no INDEXSUBTITLE_API_KEY configured)");
        }

        // 3. Fallback to pre-resolved direct_link if present
        if let Some(ref dl) = params.direct_link {
            if !dl.trim().is_empty() {
                return Ok(DownloadLink {
                    ok: true,
                    download_link: Some(dl.clone()),
                    error_message: None,
                });
            }
        }

        let cookie_is_set = user_cookie.map(|c| !c.trim().is_empty()).unwrap_or(false);
        let error_msg = if cookie_is_set {
            "TeraBox session expired (error 31045: user not exists). Please re-login via Settings -> TeraBox Cookie -> 'Sign In to TeraBox' to download full original files.".to_string()
        } else {
            "TeraBox requires an active login session to download this original file (HTTP 403 Forbidden). Please sign in via Settings -> TeraBox Cookie -> 'Sign In to TeraBox' to download.".to_string()
        };

        Err(error_msg)
    }

    #[allow(dead_code)]
    pub fn is_file_match(a: &TeraboxFileInfo, b: &TeraboxFileInfo) -> bool {
        is_file_match(a, b)
    }

    #[allow(dead_code)]
    pub fn merge_file_info(existing: &mut TeraboxFileInfo, item: &TeraboxFileInfo) {
        merge_file_info(existing, item);
    }

    #[allow(dead_code)]
    pub fn detect_file_type(name: &str) -> String {
        detect_file_type(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_file_match_by_fs_id() {
        let f1 = TeraboxFileInfo {
            is_dir: false,
            fs_id: "12345".to_string(),
            name: "a.png".to_string(),
            file_type: "image".to_string(),
            size: Some(100),
            size_formatted: None,
            category: None,
            create_time: None,
            thumb: None,
            direct_link: None,
            path: None,
        };
        let f2 = TeraboxFileInfo {
            name: "renamed.png".to_string(),
            size: Some(200),
            ..f1.clone()
        };
        assert!(TeraboxApi::is_file_match(&f1, &f2));
    }

    #[test]
    fn test_is_file_match_fallback() {
        let f1 = TeraboxFileInfo {
            is_dir: false,
            fs_id: String::new(),
            name: "a.png".to_string(),
            file_type: "image".to_string(),
            size: Some(100),
            size_formatted: None,
            category: None,
            create_time: None,
            thumb: None,
            direct_link: None,
            path: Some("/Cards/a.png".to_string()),
        };
        assert!(TeraboxApi::is_file_match(&f1, &f1.clone()));
    }

    #[test]
    fn test_merge_file_info_enriches_fields() {
        let mut existing = TeraboxFileInfo {
            is_dir: false,
            fs_id: "12345".to_string(),
            name: "a.png".to_string(),
            file_type: "image".to_string(),
            size: Some(100),
            size_formatted: None,
            category: None,
            create_time: None,
            thumb: None,
            direct_link: None,
            path: None,
        };
        let incoming = TeraboxFileInfo {
            category: Some("3".to_string()),
            create_time: Some(1700000000),
            thumb: Some("https://thumb.url".to_string()),
            direct_link: Some("https://dlink.url".to_string()),
            path: Some("/Cards/a.png".to_string()),
            ..existing.clone()
        };
        TeraboxApi::merge_file_info(&mut existing, &incoming);
        assert_eq!(existing.direct_link, Some("https://dlink.url".to_string()));
        assert_eq!(existing.thumb, Some("https://thumb.url".to_string()));
        assert_eq!(existing.category, Some("3".to_string()));
        assert_eq!(existing.create_time, Some(1700000000));
        assert_eq!(existing.path, Some("/Cards/a.png".to_string()));
    }

    #[tokio::test]
    #[ignore = "hits external TeraBox/resolver endpoints; run with --ignored --nocapture"]
    async fn live_external_terabox_smoke_test() {
        use crate::downloader::{DownloadManager, DownloadOptions, DownloadStatus};
        use crate::settings::default_api_endpoints;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let endpoints = default_api_endpoints();
        let api = TeraboxApi::new(&endpoints);

        println!("=== 1. Probing default API endpoints ===");
        let health = api.ping_endpoints().await;
        for h in &health {
            println!(
                "  - {} ({}): healthy={} offline={} latency={}ms err={:?}",
                h.name, h.id, h.healthy, h.is_offline, h.avg_latency_ms, h.last_error
            );
        }

        let candidates: Vec<String> = if let Ok(env_url) = std::env::var("TERABOX_TEST_URL") {
            vec![env_url]
        } else {
            vec![
                "https://terabox.app/s/1VYMdjlhHyTBnwXaZbuuFTA".to_string(),
                "https://terabox.app/s/1HSEb8PZRUE7Z1Tvd3ZtT0g".to_string(),
                "https://terabox.com/s/1DcGWQPuMVDgkXrFhP7AlcQ".to_string(),
            ]
        };

        println!("\n=== 2. Resolving external TeraBox share links ===");
        let mut resolved_list: Vec<(String, TeraboxInfo)> = Vec::new();
        for url in &candidates {
            println!("  Trying: {}", url);
            // Also inspect default Cloudflare worker response directly for diagnostics
            if let Ok(resp) = api
                .client
                .get(format!(
                    "https://teralace.secretrizqi.workers.dev/?url={}",
                    urlencoding::encode(url)
                ))
                .send()
                .await
            {
                let st = resp.status();
                let txt = resp.text().await.unwrap_or_default();
                let preview: String = txt.chars().take(220).collect();
                println!("    [worker raw] HTTP {} -> {}", st, preview.replace('\n', " "));
            }
            match api.get_info(url, None).await {
                Ok(info) if info.ok && !info.list.is_empty() => {
                    println!(
                        "  SUCCESS via {:?}: {} item(s), surl={:?}, shareid={}, uk={}, has_sign={}, ts={}, first_has_dlink={}",
                        info.resolved_by,
                        info.list.len(),
                        info.surl,
                        info.shareid,
                        info.uk,
                        !info.sign.is_empty(),
                        info.timestamp,
                        info.list.first().and_then(|f| f.direct_link.as_ref()).is_some()
                    );
                    assert!(
                        info.surl.as_deref().map(|s| !s.is_empty()).unwrap_or(false),
                        "expected surl to be preserved on TeraboxInfo"
                    );
                    resolved_list.push((url.clone(), info));
                }
                Ok(info) => println!("  Empty/not-ok result: {:?}", info.error_message),
                Err(e) => println!("  Failed: {}", e),
            }
        }

        // Prefer a resolved share that already has a direct_link or sign, otherwise first resolved
        let (source_url, info) = resolved_list
            .iter()
            .find(|(_, i)| {
                i.list.iter().any(|f| f.direct_link.is_some()) || !i.sign.is_empty()
            })
            .cloned()
            .or_else(|| resolved_list.into_iter().next())
            .expect("No candidate external TeraBox URL resolved");

        // Find a downloadable file (entering first subfolder if root only contains folders)
        let mut target_file = info
            .list
            .iter()
            .filter(|f| !f.is_dir)
            .min_by_key(|f| f.size.unwrap_or(i64::MAX))
            .cloned();

        if target_file.is_none() {
            if let Some(folder) = info.list.iter().find(|f| f.is_dir) {
                let folder_path = folder
                    .path
                    .clone()
                    .unwrap_or_else(|| format!("/{}", folder.name));
                println!(
                    "\n=== 2b. Opening subfolder '{}' ===",
                    folder_path
                );
                let sub_items = api
                    .get_folder_contents(info.surl.as_deref().unwrap_or(&source_url), &folder_path, None)
                    .await
                    .expect("get_folder_contents failed");
                println!("  Subfolder returned {} item(s)", sub_items.len());
                target_file = sub_items
                    .into_iter()
                    .filter(|f| !f.is_dir)
                    .min_by_key(|f| f.size.unwrap_or(i64::MAX));
            }
        }

        let file = target_file.expect("No non-directory file found in share link");
        println!(
            "\n=== 3. Resolving direct download link for '{}' ({:?} bytes, has_dlink={}) ===",
            file.name,
            file.size,
            file.direct_link.is_some()
        );

        let params = DownloadParams {
            shareid: info.shareid,
            uk: info.uk,
            sign: info.sign.clone(),
            timestamp: info.timestamp,
            fs_id: file.fs_id.clone(),
            mode: 2,
            direct_link: file.direct_link.clone(),
            path: file.path.clone(),
            surl: info.surl.clone(),
        };

        let user_cookie = std::env::var("TERABOX_COOKIE")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let has_auth = user_cookie.is_some()
            || std::env::var("INDEXSUBTITLE_API_KEY")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .is_some();

        let link_res = api
            .get_download_link(params, user_cookie.as_deref(), None)
            .await;

        let download_url = match link_res {
            Ok(link) => link.download_link.expect("missing download_link"),
            Err(err) if !has_auth && err.contains("403 Forbidden") => {
                println!(
                    "  Expected guest-mode 403 without TERABOX_COOKIE/INDEXSUBTITLE_API_KEY: {}",
                    err
                );
                return;
            }
            Err(err) => panic!("get_download_link failed: {}", err),
        };
        println!("  Resolved download link (prefix): {}...", &download_url[..download_url.len().min(80)]);

        println!("\n=== 4. Downloading via embedded DownloadManager ===");
        let temp_dir = std::env::temp_dir().join(format!("teralace_live_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let mgr = DownloadManager::new();
        let events_count = Arc::new(AtomicUsize::new(0));
        let events_count_c = events_count.clone();
        mgr.set_progress_callback(Arc::new(move |infos| {
            if !infos.is_empty() {
                events_count_c.fetch_add(1, Ordering::Relaxed);
            }
        }))
        .await;

        let mut headers = Vec::new();
        if let Some(formatted) = user_cookie
            .as_deref()
            .and_then(crate::terabox::format_cookie_header)
        {
            headers.push(("Cookie".to_string(), formatted));
        }

        let gid = mgr
            .add_download(
                &download_url,
                Some(DownloadOptions {
                    dir: Some(temp_dir.to_string_lossy().to_string()),
                    out: Some(file.name.clone()),
                    headers: if headers.is_empty() { None } else { Some(headers) },
                    resume_key: Some(file.fs_id.clone()),
                    ..Default::default()
                }),
            )
            .await
            .expect("add_download failed");

        let mut final_info = mgr.get_status(&gid).await.unwrap();
        for _ in 0..120 {
            final_info = mgr.get_status(&gid).await.unwrap();
            if matches!(
                final_info.status,
                DownloadStatus::Complete | DownloadStatus::Error | DownloadStatus::Removed
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        println!(
            "  Final status: {:?}, downloaded={} / {}, progress={:.1}%, events={}, err={:?}",
            final_info.status,
            final_info.downloaded,
            final_info.total_size,
            final_info.progress,
            events_count.load(Ordering::Relaxed),
            final_info.error_message
        );

        if final_info.status == DownloadStatus::Complete {
            let path = std::path::PathBuf::from(final_info.file_path.as_deref().unwrap());
            let disk_len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            println!("  Saved on disk: {} ({} bytes)", path.display(), disk_len);
            assert!(disk_len > 0, "downloaded file is empty");
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
