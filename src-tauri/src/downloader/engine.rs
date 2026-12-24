use crate::downloader::throttle::BandwidthLimiter;
use crate::downloader::types::{DownloadInfo, DownloadOptions, DownloadStatus, ResumeMeta};
use crate::fs_utils::{sanitize_filename, unique_file_path};
use futures_util::StreamExt;
use reqwest::header::{ACCEPT_RANGES, CONTENT_LENGTH, RANGE, REFERER, USER_AGENT};
use reqwest::Client;
use std::collections::HashMap;
use std::error::Error as StdError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::fs::{File, OpenOptions};
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, Notify, RwLock};
use tokio::task::JoinHandle;

const CHUNK_USER_AGENT: &str = "netdisk;P2SP;2.2.60.2";
const MAX_PART_ATTEMPTS: usize = 5;
const MAX_STREAM_ATTEMPTS: usize = 4;

enum WorkerOutcome {
    Complete,
    Paused,
    Cancelled,
}

#[derive(Clone, Debug)]
struct HeaderProfile {
    user_agent: String,
    referer: Option<String>,
    send_cookie: bool,
}

fn format_reqwest_error(err: &reqwest::Error) -> String {
    let mut deepest: Option<String> = None;
    let mut source = err.source();
    while let Some(s) = source {
        let msg = s.to_string();
        if !msg.is_empty() {
            deepest = Some(msg);
        }
        source = s.source();
    }
    match deepest {
        Some(cause) => format!("{} ({})", err, cause),
        None => err.to_string(),
    }
}

fn retry_backoff(attempt: usize) -> Duration {
    let ms = 500u64.saturating_mul(1u64 << attempt.min(3));
    Duration::from_millis(ms.min(4000))
}

fn is_transient_status(status: reqwest::StatusCode) -> bool {
    let code = status.as_u16();
    code == 408 || code == 429 || code >= 500
}

fn is_explicit_session_error(body: &str) -> bool {
    body.contains("31045")
        || body.contains("user not exists")
        || body.contains("400310")
        || body.contains("need verify_v2")
}

fn format_http_error_from_body(status: reqwest::StatusCode, body_preview: &str) -> String {
    if body_preview.contains("31045") || body_preview.contains("user not exists") {
        "HTTP 403 Forbidden: user not exists (TeraBox session cookie 'ndus' required)".to_string()
    } else if body_preview.contains("400310") || body_preview.contains("need verify_v2") {
        "HTTP 403 Forbidden: verification required (TeraBox session cookie 'ndus' required)"
            .to_string()
    } else if status.as_u16() == 403 {
        "HTTP 403 Forbidden: Access denied by TeraBox CDN".to_string()
    } else {
        format!("Server returned HTTP {}", status)
    }
}

/// Deterministic 12-hex-char FNV-1a hash so `.part` / `.tlmeta` suffixes are unique and safe.
pub fn short_task_key(raw: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in raw.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:012x}", hash & 0x0000_ffff_ffff_ffff)
}

/// Appends a unique task key and part index instead of replacing the file extension.
pub fn part_file_path(final_path: &Path, task_key: &str, index: usize) -> PathBuf {
    let mut name = final_path.as_os_str().to_os_string();
    name.push(format!(".{}.part{}", task_key, index));
    PathBuf::from(name)
}

pub fn single_part_file_path(final_path: &Path, task_key: &str) -> PathBuf {
    let mut name = final_path.as_os_str().to_os_string();
    name.push(format!(".{}.part", task_key));
    PathBuf::from(name)
}

pub fn meta_file_path(base_target: &Path, task_key: &str) -> PathBuf {
    let mut name = base_target.as_os_str().to_os_string();
    name.push(format!(".{}.tlmeta", task_key));
    PathBuf::from(name)
}

fn chunk_range(total_size: u64, chunk_count: usize, index: usize) -> (u64, u64) {
    let chunk_size = total_size / (chunk_count as u64);
    let start = index as u64 * chunk_size;
    let end = if index + 1 == chunk_count {
        total_size - 1
    } else {
        (index as u64 + 1) * chunk_size - 1
    };
    (start, end)
}

fn file_len_sync(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn load_resume_meta(path: &Path) -> Option<ResumeMeta> {
    let content = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<ResumeMeta>(&content).ok()
}

async fn save_resume_meta(path: &Path, meta: &ResumeMeta) {
    if let Ok(json) = serde_json::to_string(meta) {
        let _ = tokio::fs::write(path, json).await;
    }
}

fn apply_download_headers(
    mut req: reqwest::RequestBuilder,
    custom_headers: &[(String, String)],
    profile: &HeaderProfile,
) -> reqwest::RequestBuilder {
    req = req.header(USER_AGENT, &profile.user_agent);
    if let Some(ref r) = profile.referer {
        req = req.header(REFERER, r);
    }
    for (k, v) in custom_headers {
        if !k.eq_ignore_ascii_case("referer") && !k.eq_ignore_ascii_case("user-agent") {
            if !profile.send_cookie && k.eq_ignore_ascii_case("cookie") {
                continue;
            }
            req = req.header(k, v);
        }
    }
    req
}

fn dedup_referers(raw: Vec<Option<String>>) -> Vec<Option<String>> {
    let mut seen = Vec::new();
    for item in raw {
        if !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen
}

#[derive(Clone)]
pub struct DownloadTask {
    pub gid: String,
    pub task_key: String,
    pub url: String,
    pub filename: String,
    pub filepath: PathBuf,
    pub meta_path: PathBuf,
    pub total_size: Arc<AtomicU64>,
    pub downloaded: Arc<AtomicU64>,
    pub speed: Arc<AtomicU64>,
    pub status: Arc<RwLock<DownloadStatus>>,
    pub error_message: Arc<RwLock<Option<String>>>,
    pub cancel_flag: Arc<AtomicBool>,
    pub pause_flag: Arc<AtomicBool>,
    pub state_notify: Arc<Notify>,
    pub headers: Vec<(String, String)>,
    pub max_conn: usize,
    pub task_limiter: Arc<BandwidthLimiter>,
    pub global_limiter: Arc<BandwidthLimiter>,
    cached_profile: Arc<RwLock<Option<HeaderProfile>>>,
    profile_probe_lock: Arc<Mutex<()>>,
    worker_handle: Arc<Mutex<Option<JoinHandle<()>>>>,
    last_chunk_count: Arc<AtomicU64>,
}

impl DownloadTask {
    async fn to_info(&self) -> DownloadInfo {
        let downloaded = self.downloaded.load(Ordering::Relaxed);
        let total = self.total_size.load(Ordering::Relaxed);
        let speed = self.speed.load(Ordering::Relaxed);
        let status = self.status.read().await.clone();
        let error = self.error_message.read().await.clone();

        let progress = if total == 0 {
            0.0
        } else {
            ((downloaded as f64 / total as f64) * 100.0).min(100.0)
        };

        DownloadInfo {
            gid: self.gid.clone(),
            filename: self.filename.clone(),
            total_size: total,
            downloaded,
            speed,
            progress,
            status,
            error_message: error,
            file_path: Some(self.filepath.to_string_lossy().to_string()),
        }
    }

    fn is_stopped(&self) -> bool {
        self.cancel_flag.load(Ordering::Relaxed) || self.pause_flag.load(Ordering::Relaxed)
    }

    fn stop_outcome(&self) -> WorkerOutcome {
        if self.cancel_flag.load(Ordering::Relaxed) {
            WorkerOutcome::Cancelled
        } else {
            WorkerOutcome::Paused
        }
    }
}

pub type ProgressCallback = Arc<dyn Fn(Vec<DownloadInfo>) + Send + Sync>;

pub struct DownloadManager {
    client: Client,
    no_redirect_client: Client,
    tasks: Arc<RwLock<HashMap<String, DownloadTask>>>,
    default_download_dir: Arc<RwLock<PathBuf>>,
    max_connections: Arc<RwLock<usize>>,
    global_limiter: Arc<BandwidthLimiter>,
    per_download_limit_kb: Arc<AtomicU64>,
    progress_callback: Arc<RwLock<Option<ProgressCallback>>>,
    emitter_started: Arc<AtomicBool>,
}

impl DownloadManager {
    pub fn new() -> Self {
        Self::with_proxy_mode(false)
    }

    #[cfg(test)]
    fn new_for_test() -> Self {
        Self::with_proxy_mode(true)
    }

    fn with_proxy_mode(no_proxy: bool) -> Self {
        let mut client_builder = Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(45))
            .pool_idle_timeout(Duration::from_secs(30))
            .tcp_keepalive(Duration::from_secs(15))
            .user_agent(CHUNK_USER_AGENT)
            .referer(true)
            .redirect(reqwest::redirect::Policy::limited(10));
        let mut no_redir_builder = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none());
        if no_proxy {
            client_builder = client_builder.no_proxy();
            no_redir_builder = no_redir_builder.no_proxy();
        }
        let client = client_builder
            .build()
            .expect("Failed to build downloader HTTP client");
        let no_redirect_client = no_redir_builder
            .build()
            .expect("Failed to build downloader redirect-probe client");

        #[cfg(target_os = "android")]
        let default_dir = PathBuf::from("/storage/emulated/0/Download/Teralace");

        #[cfg(not(target_os = "android"))]
        let default_dir = dirs::download_dir()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
            .join("Teralace");

        #[cfg(target_os = "android")]
        let default_max_conn = 4;
        #[cfg(not(target_os = "android"))]
        let default_max_conn = 8;

        Self {
            client,
            no_redirect_client,
            tasks: Arc::new(RwLock::new(HashMap::new())),
            default_download_dir: Arc::new(RwLock::new(default_dir)),
            max_connections: Arc::new(RwLock::new(default_max_conn)),
            global_limiter: Arc::new(BandwidthLimiter::new(0)),
            per_download_limit_kb: Arc::new(AtomicU64::new(0)),
            progress_callback: Arc::new(RwLock::new(None)),
            emitter_started: Arc::new(AtomicBool::new(false)),
        }
    }

    pub async fn set_progress_callback(&self, callback: ProgressCallback) {
        *self.progress_callback.write().await = Some(callback);
        if self
            .emitter_started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            let tasks = self.tasks.clone();
            let progress_callback = self.progress_callback.clone();
            tokio::spawn(async move {
                let mut had_active = false;
                loop {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    let snapshot = {
                        let map = tasks.read().await;
                        if map.is_empty() {
                            if had_active {
                                had_active = false;
                                if let Some(ref cb) = *progress_callback.read().await {
                                    cb(Vec::new());
                                }
                            }
                            continue;
                        }
                        map.values().cloned().collect::<Vec<_>>()
                    };

                    let mut infos = Vec::with_capacity(snapshot.len());
                    let mut any_active = false;
                    for t in &snapshot {
                        let info = t.to_info().await;
                        if info.status == DownloadStatus::Active
                            || info.status == DownloadStatus::Waiting
                        {
                            any_active = true;
                        }
                        infos.push(info);
                    }

                    if any_active || had_active {
                        if let Some(ref cb) = *progress_callback.read().await {
                            cb(infos);
                        }
                    }
                    had_active = any_active;
                }
            });
        }
    }

    async fn emit_single_task(&self, task: &DownloadTask) {
        if let Some(ref cb) = *self.progress_callback.read().await {
            let info = task.to_info().await;
            cb(vec![info]);
        }
    }

    pub async fn set_default_dir(&self, dir: PathBuf) {
        let mut d = self.default_download_dir.write().await;
        *d = dir;
    }

    pub async fn get_default_dir(&self) -> PathBuf {
        self.default_download_dir.read().await.clone()
    }

    pub async fn set_max_connections(&self, count: usize) {
        let mut c = self.max_connections.write().await;
        *c = count.clamp(1, 16);
    }

    pub async fn set_bandwidth_limits(&self, overall_kb_per_sec: u64, per_download_kb_per_sec: u64) {
        self.global_limiter.set_limit_kb_per_sec(overall_kb_per_sec);
        self.per_download_limit_kb
            .store(per_download_kb_per_sec, Ordering::Relaxed);
        let map = self.tasks.read().await;
        for task in map.values() {
            task.task_limiter
                .set_limit_kb_per_sec(per_download_kb_per_sec);
        }
    }

    /// Adds and immediately begins a new download (resuming on-disk parts when `resume_key` matches).
    pub async fn add_download(
        &self,
        url: &str,
        options: Option<DownloadOptions>,
    ) -> Result<String, String> {
        let gid = uuid::Uuid::new_v4().to_string();
        let opts = options.unwrap_or_default();

        #[allow(unused_mut)]
        let mut target_dir = if let Some(dir_str) = opts.dir.filter(|s| !s.trim().is_empty()) {
            PathBuf::from(dir_str)
        } else {
            self.get_default_dir().await
        };

        // Ensure destination folder exists, with resilient fallback for Android scoped storage
        if let Err(e) = tokio::fs::create_dir_all(&target_dir).await {
            #[cfg(target_os = "android")]
            {
                let mut resolved = false;
                let fallbacks = [
                    PathBuf::from("/storage/emulated/0/Download/Teralace"),
                    PathBuf::from("/storage/emulated/0/Download"),
                    PathBuf::from("/sdcard/Download"),
                    PathBuf::from("/data/data/com.teralace.downloader/files/Download"),
                ];
                for fb in &fallbacks {
                    if tokio::fs::create_dir_all(fb).await.is_ok() {
                        target_dir = fb.clone();
                        resolved = true;
                        break;
                    }
                }
                if !resolved {
                    return Err(format!(
                        "Failed to create download folder on Android: {}",
                        e
                    ));
                }
            }
            #[cfg(not(target_os = "android"))]
            {
                return Err(format!("Failed to create download folder: {}", e));
            }
        }

        let raw_filename = opts
            .out
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| Self::extract_filename_from_url(url));
        let sanitized_name = sanitize_filename(&raw_filename);
        let task_key = short_task_key(opts.resume_key.as_deref().unwrap_or(&gid));

        let base_target = target_dir.join(&sanitized_name);
        let meta_path = meta_file_path(&base_target, &task_key);

        // Reuse destination path when resuming an existing partial download; otherwise auto-rename
        let existing_meta = load_resume_meta(&meta_path);
        let filepath = if let Some(ref meta) = existing_meta {
            let p = PathBuf::from(&meta.final_path);
            if p.parent().is_some() {
                p
            } else {
                unique_file_path(&base_target)
            }
        } else {
            unique_file_path(&base_target)
        };
        let effective_filename = filepath
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&sanitized_name)
            .to_string();

        if let Some(parent) = filepath.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }

        let headers = opts.headers.unwrap_or_default();
        let max_conn = opts
            .max_connections
            .unwrap_or(*self.max_connections.read().await)
            .clamp(1, 16);
        let task_limit = self.per_download_limit_kb.load(Ordering::Relaxed);

        let task = DownloadTask {
            gid: gid.clone(),
            task_key,
            url: url.to_string(),
            filename: effective_filename,
            filepath,
            meta_path,
            total_size: Arc::new(AtomicU64::new(existing_meta.as_ref().map(|m| m.total_size).unwrap_or(0))),
            downloaded: Arc::new(AtomicU64::new(0)),
            speed: Arc::new(AtomicU64::new(0)),
            status: Arc::new(RwLock::new(DownloadStatus::Active)),
            error_message: Arc::new(RwLock::new(None)),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            pause_flag: Arc::new(AtomicBool::new(false)),
            state_notify: Arc::new(Notify::new()),
            headers,
            max_conn,
            task_limiter: Arc::new(BandwidthLimiter::new(task_limit)),
            global_limiter: self.global_limiter.clone(),
            cached_profile: Arc::new(RwLock::new(None)),
            profile_probe_lock: Arc::new(Mutex::new(())),
            worker_handle: Arc::new(Mutex::new(None)),
            last_chunk_count: Arc::new(AtomicU64::new(
                existing_meta.as_ref().map(|m| m.chunk_count as u64).unwrap_or(0),
            )),
        };

        {
            let mut map = self.tasks.write().await;
            map.insert(gid.clone(), task.clone());
        }

        self.spawn_worker(task).await;
        Ok(gid)
    }

    async fn spawn_worker(&self, task: DownloadTask) {
        let client = self.client.clone();
        let no_redirect_client = self.no_redirect_client.clone();
        let progress_callback = self.progress_callback.clone();
        let task_for_worker = task.clone();
        let handle = tokio::spawn(async move {
            Self::run_download_task(
                client,
                no_redirect_client,
                task_for_worker.clone(),
                progress_callback,
            )
            .await;
        });
        *task.worker_handle.lock().await = Some(handle);
    }

    fn get_candidate_referers(
        url_str: &str,
        custom_headers: &[(String, String)],
    ) -> Vec<Option<String>> {
        for (k, v) in custom_headers {
            if k.eq_ignore_ascii_case("referer") {
                return vec![Some(v.clone()), None];
            }
        }

        let mut list = Vec::new();

        if let Ok(parsed) = url::Url::parse(url_str) {
            if let Some(host) = parsed.host_str() {
                let h = host.to_lowercase();
                if h.ends_with("nephobox.com") {
                    list.push(Some("https://www.nephobox.com/".to_string()));
                } else if h.ends_with("terabox.app") {
                    list.push(Some("https://www.terabox.app/".to_string()));
                } else if h.ends_with("terabox.com") {
                    list.push(Some("https://www.terabox.com/".to_string()));
                } else if h.ends_with("1024tera.com") {
                    list.push(Some("https://www.1024tera.com/".to_string()));
                } else if h.ends_with("4funbox.com") {
                    list.push(Some("https://www.4funbox.com/".to_string()));
                } else if h.ends_with("mirrobox.com") {
                    list.push(Some("https://www.mirrobox.com/".to_string()));
                } else if h.ends_with("momerybox.com") {
                    list.push(Some("https://www.momerybox.com/".to_string()));
                } else if h.ends_with("tibabox.com") {
                    list.push(Some("https://www.tibabox.com/".to_string()));
                } else {
                    list.push(Some(format!("https://{}/", host)));
                }
            }
        }

        list.push(None);
        list.push(Some("https://dm.terabox.com/".to_string()));
        list.push(Some("https://www.terabox.app/".to_string()));
        list.push(Some("https://www.terabox.com/".to_string()));
        list.push(Some("https://teralace.secretrizqi.workers.dev/".to_string()));

        dedup_referers(list)
    }

    async fn resolve_final_download_url(
        no_redirect_client: &Client,
        url_str: &str,
        headers: &[(String, String)],
        referer: Option<&str>,
    ) -> String {
        let profile = HeaderProfile {
            user_agent: CHUNK_USER_AGENT.to_string(),
            referer: referer.map(ToOwned::to_owned),
            send_cookie: true,
        };

        let mut current_url = url_str.to_string();
        for _ in 0..5 {
            let mut redirected = false;
            let req = apply_download_headers(no_redirect_client.head(&current_url), headers, &profile);
            if let Ok(resp) = req.send().await {
                if resp.status().is_redirection() {
                    if let Some(loc_str) = resp.headers().get("location").and_then(|l| l.to_str().ok())
                    {
                        if loc_str.starts_with("http") {
                            log::info!(
                                "[Downloader] Resolved redirect (HEAD): {} -> {}",
                                current_url,
                                loc_str
                            );
                            current_url = loc_str.to_string();
                            redirected = true;
                        }
                    }
                }
            }

            if !redirected {
                let get_req = apply_download_headers(
                    no_redirect_client.get(&current_url).header(RANGE, "bytes=0-0"),
                    headers,
                    &profile,
                );
                if let Ok(resp) = get_req.send().await {
                    if resp.status().is_redirection() {
                        if let Some(loc_str) =
                            resp.headers().get("location").and_then(|l| l.to_str().ok())
                        {
                            if loc_str.starts_with("http") {
                                log::info!(
                                    "[Downloader] Resolved redirect (GET): {} -> {}",
                                    current_url,
                                    loc_str
                                );
                                current_url = loc_str.to_string();
                                redirected = true;
                            }
                        }
                    }
                }
            }

            if !redirected {
                break;
            }
        }
        current_url
    }

    async fn run_download_task(
        client: Client,
        no_redirect_client: Client,
        task: DownloadTask,
        progress_callback: Arc<RwLock<Option<ProgressCallback>>>,
    ) {
        let has_cookie = task
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("cookie"));
        log::info!(
            "[Downloader] Starting task for '{}' (has_cookie: {}, url: {})",
            task.filename,
            has_cookie,
            task.url
        );

        let candidate_referers = Self::get_candidate_referers(&task.url, &task.headers);
        let first_referer = candidate_referers.first().cloned().flatten();
        let effective_url = Self::resolve_final_download_url(
            &no_redirect_client,
            &task.url,
            &task.headers,
            first_referer.as_deref(),
        )
        .await;

        if task.is_stopped() {
            Self::finalize_status(&task, Ok(task.stop_outcome()), &progress_callback).await;
            return;
        }

        let is_cdn_redirect = effective_url != task.url
            && (effective_url.contains("pkey=") || effective_url.contains("sign="));

        let mut total_size: u64 = 0;
        let mut supports_range = false;
        let mut chosen_profile = HeaderProfile {
            user_agent: CHUNK_USER_AGENT.to_string(),
            referer: first_referer,
            send_cookie: !is_cdn_redirect,
        };
        let mut probe_succeeded = false;

        // 1. GET Range: bytes=0-0 probe with candidate referers
        for ref_opt in &candidate_referers {
            if task.is_stopped() {
                Self::finalize_status(&task, Ok(task.stop_outcome()), &progress_callback).await;
                return;
            }
            let profile = HeaderProfile {
                user_agent: CHUNK_USER_AGENT.to_string(),
                referer: ref_opt.clone(),
                send_cookie: !is_cdn_redirect,
            };
            let req = apply_download_headers(
                client.get(&effective_url).header(RANGE, "bytes=0-0"),
                &task.headers,
                &profile,
            );
            if let Ok(resp) = req.send().await {
                let status = resp.status();
                if status.as_u16() == 206 {
                    supports_range = true;
                    if let Some(total_str) = resp
                        .headers()
                        .get("content-range")
                        .and_then(|cr| cr.to_str().ok())
                        .and_then(|s| s.split('/').next_back())
                    {
                        total_size = total_str.parse::<u64>().unwrap_or(0);
                    }
                    chosen_profile = profile;
                    probe_succeeded = true;
                    log::info!("[Downloader] Probe succeeded (206) with referer: {:?}", ref_opt);
                    break;
                } else if status.is_success() {
                    if let Some(cl) = resp
                        .headers()
                        .get(CONTENT_LENGTH)
                        .and_then(|v| v.to_str().ok())
                    {
                        total_size = cl.parse::<u64>().unwrap_or(0);
                    }
                    chosen_profile = profile;
                    probe_succeeded = true;
                    log::info!("[Downloader] Probe succeeded (200) with referer: {:?}", ref_opt);
                    break;
                }
            }
        }

        // 2. Fallback HEAD probe
        if !probe_succeeded {
            for ref_opt in &candidate_referers {
                if task.is_stopped() {
                    Self::finalize_status(&task, Ok(task.stop_outcome()), &progress_callback).await;
                    return;
                }
                let profile = HeaderProfile {
                    user_agent: CHUNK_USER_AGENT.to_string(),
                    referer: ref_opt.clone(),
                    send_cookie: !is_cdn_redirect,
                };
                let req = apply_download_headers(client.head(&effective_url), &task.headers, &profile);
                if let Ok(resp) = req.send().await {
                    if resp.status().is_success() {
                        if let Some(cl) = resp
                            .headers()
                            .get(CONTENT_LENGTH)
                            .and_then(|v| v.to_str().ok())
                        {
                            total_size = cl.parse::<u64>().unwrap_or(0);
                        }
                        if let Some(ar) = resp
                            .headers()
                            .get(ACCEPT_RANGES)
                            .and_then(|v| v.to_str().ok())
                        {
                            supports_range = ar.to_lowercase().contains("bytes");
                        }
                        chosen_profile = profile;
                        log::info!("[Downloader] HEAD probe succeeded with referer: {:?}", ref_opt);
                        break;
                    }
                }
            }
        }

        *task.cached_profile.write().await = Some(chosen_profile);
        task.total_size.store(total_size, Ordering::SeqCst);

        // Speed monitor task (exponential moving average; tracks baseline to avoid resume spikes)
        let task_clone = task.clone();
        let speed_baseline = Arc::new(AtomicU64::new(task.downloaded.load(Ordering::Relaxed)));
        let speed_baseline_monitor = speed_baseline.clone();
        let monitor_handle = tokio::spawn(async move {
            let mut last_downloaded = speed_baseline_monitor.load(Ordering::Relaxed);
            let mut last_baseline = last_downloaded;
            let mut smoothed_speed = 0u64;
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                    _ = task_clone.state_notify.notified() => break,
                }
                if task_clone.is_stopped() {
                    break;
                }
                let baseline_now = speed_baseline_monitor.load(Ordering::Relaxed);
                if baseline_now != last_baseline {
                    last_baseline = baseline_now;
                    last_downloaded = baseline_now;
                    smoothed_speed = 0;
                    continue;
                }
                let current = task_clone.downloaded.load(Ordering::Relaxed);
                let instant_speed = current.saturating_sub(last_downloaded).saturating_mul(2);
                last_downloaded = current;

                smoothed_speed = if smoothed_speed == 0 {
                    instant_speed
                } else if instant_speed == 0 {
                    (smoothed_speed * 3) / 4
                } else {
                    (smoothed_speed * 3 + instant_speed * 2) / 5
                };

                task_clone.speed.store(smoothed_speed, Ordering::Relaxed);

                let status = task_clone.status.read().await;
                if matches!(
                    *status,
                    DownloadStatus::Complete | DownloadStatus::Error | DownloadStatus::Paused
                ) {
                    break;
                }
            }
        });

        let existing_meta = load_resume_meta(&task.meta_path);

        let download_result = if supports_range && total_size > 2 * 1024 * 1024 {
            let size_cap = if total_size < 16 * 1024 * 1024 { 4 } else { 16 };
            let chunk_count = match existing_meta {
                Some(ref m) if m.supports_range && m.total_size == total_size && m.chunk_count >= 2 => {
                    m.chunk_count
                }
                _ => {
                    // Metadata changed or missing -> clear stale parts before starting fresh chunk layout
                    Self::cleanup_task_artifacts(&task.filepath, &task.task_key, &task.meta_path, task.last_chunk_count.load(Ordering::Relaxed) as usize).await;
                    task.max_conn.min(size_cap).clamp(2, 16)
                }
            };

            task.last_chunk_count.store(chunk_count as u64, Ordering::Relaxed);
            save_resume_meta(
                &task.meta_path,
                &ResumeMeta {
                    total_size,
                    chunk_count,
                    supports_range: true,
                    final_path: task.filepath.to_string_lossy().to_string(),
                },
            )
            .await;

            match Self::download_chunked_parts(&client, &task, &effective_url, total_size, chunk_count, &speed_baseline).await {
                Ok(outcome) => Ok(outcome),
                // Preserve `.partN` files on HTTP 403 so queue link auto-refetch resumes from disk!
                Err(chunk_err) if chunk_err.contains("403") => Err(chunk_err),
                Err(chunk_err) if !task.is_stopped() => {
                    log::warn!(
                        "[Downloader] Chunked download failed for '{}': {}. Falling back to single-stream download...",
                        task.filename,
                        chunk_err
                    );
                    Self::cleanup_parts(&Self::part_paths_for(&task.filepath, &task.task_key, chunk_count)).await;
                    task.downloaded.store(0, Ordering::Relaxed);
                    speed_baseline.store(0, Ordering::Relaxed);
                    save_resume_meta(
                        &task.meta_path,
                        &ResumeMeta {
                            total_size,
                            chunk_count: 1,
                            supports_range,
                            final_path: task.filepath.to_string_lossy().to_string(),
                        },
                    )
                    .await;
                    task.last_chunk_count.store(1, Ordering::Relaxed);
                    Self::download_single_stream(&client, &task, &effective_url, supports_range, &speed_baseline).await
                }
                Err(e) => Err(e),
            }
        } else {
            save_resume_meta(
                &task.meta_path,
                &ResumeMeta {
                    total_size,
                    chunk_count: 1,
                    supports_range,
                    final_path: task.filepath.to_string_lossy().to_string(),
                },
            )
            .await;
            task.last_chunk_count.store(1, Ordering::Relaxed);
            Self::download_single_stream(&client, &task, &effective_url, supports_range, &speed_baseline).await
        };

        monitor_handle.abort();
        task.speed.store(0, Ordering::Relaxed);
        Self::finalize_status(&task, download_result, &progress_callback).await;
    }

    async fn finalize_status(
        task: &DownloadTask,
        result: Result<WorkerOutcome, String>,
        progress_callback: &Arc<RwLock<Option<ProgressCallback>>>,
    ) {
        match result {
            Ok(WorkerOutcome::Complete) => {
                if !task.is_stopped() {
                    *task.status.write().await = DownloadStatus::Complete;
                    *task.error_message.write().await = None;
                }
            }
            Ok(WorkerOutcome::Paused) => {
                if !task.cancel_flag.load(Ordering::Relaxed) {
                    *task.status.write().await = DownloadStatus::Paused;
                }
            }
            Ok(WorkerOutcome::Cancelled) => {
                *task.status.write().await = DownloadStatus::Removed;
            }
            Err(e) => {
                if task.cancel_flag.load(Ordering::Relaxed) {
                    *task.status.write().await = DownloadStatus::Removed;
                } else if task.pause_flag.load(Ordering::Relaxed) {
                    *task.status.write().await = DownloadStatus::Paused;
                } else {
                    *task.status.write().await = DownloadStatus::Error;
                    *task.error_message.write().await = Some(e);
                }
            }
        }

        if let Some(ref cb) = *progress_callback.read().await {
            let info = task.to_info().await;
            cb(vec![info]);
        }
    }

    fn part_paths_for(final_path: &Path, task_key: &str, chunk_count: usize) -> Vec<PathBuf> {
        (0..chunk_count)
            .map(|i| part_file_path(final_path, task_key, i))
            .collect()
    }

    async fn cleanup_task_artifacts(
        final_path: &Path,
        task_key: &str,
        meta_path: &Path,
        chunk_count: usize,
    ) {
        let count = chunk_count.max(16);
        for i in 0..count {
            let _ = tokio::fs::remove_file(part_file_path(final_path, task_key, i)).await;
        }
        let _ = tokio::fs::remove_file(single_part_file_path(final_path, task_key)).await;
        let _ = tokio::fs::remove_file(meta_path).await;
    }

    async fn download_chunked_parts(
        client: &Client,
        task: &DownloadTask,
        effective_url: &str,
        total_size: u64,
        chunk_count: usize,
        speed_baseline: &AtomicU64,
    ) -> Result<WorkerOutcome, String> {
        let part_paths = Self::part_paths_for(&task.filepath, &task.task_key, chunk_count);

        // Preload already-downloaded bytes from existing `.partN` files on disk
        let mut initial_total = 0u64;
        let mut existing_lens = Vec::with_capacity(chunk_count);
        for (i, path) in part_paths.iter().enumerate() {
            let (start, end) = chunk_range(total_size, chunk_count, i);
            let expected_len = end.saturating_sub(start).saturating_add(1);
            let len = file_len_sync(path).min(expected_len);
            existing_lens.push(len);
            initial_total = initial_total.saturating_add(len);
        }
        task.downloaded.store(initial_total, Ordering::Relaxed);
        speed_baseline.store(initial_total, Ordering::Relaxed);

        let part_abort = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::with_capacity(chunk_count);
        for (i, part_path) in part_paths.iter().enumerate() {
            let (start, end) = chunk_range(total_size, chunk_count, i);
            let already_written = existing_lens[i];
            let client_c = client.clone();
            let task_c = task.clone();
            let url_c = effective_url.to_string();
            let part_c = part_path.clone();
            let abort_c = part_abort.clone();

            handles.push(tokio::spawn(async move {
                Self::download_part(client_c, task_c, url_c, part_c, start, end, already_written, abort_c).await
            }));
        }

        let mut first_err: Option<String> = None;
        for handle in handles {
            match handle.await {
                Ok(Ok(WorkerOutcome::Complete)) => {}
                Ok(Ok(WorkerOutcome::Paused)) | Ok(Ok(WorkerOutcome::Cancelled)) => {
                    // Wait for sibling tasks (they also received notify)
                }
                Ok(Err(e)) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                        part_abort.store(true, Ordering::Relaxed);
                        task.state_notify.notify_waiters();
                    }
                }
                Err(join_err) => {
                    if first_err.is_none() && !task.is_stopped() {
                        first_err = Some(format!("Chunk worker error: {}", join_err));
                        part_abort.store(true, Ordering::Relaxed);
                        task.state_notify.notify_waiters();
                    }
                }
            }
        }

        if task.cancel_flag.load(Ordering::Relaxed) {
            Self::cleanup_parts(&part_paths).await;
            let _ = tokio::fs::remove_file(&task.meta_path).await;
            return Ok(WorkerOutcome::Cancelled);
        }
        if task.pause_flag.load(Ordering::Relaxed) {
            // Keep `.partN` and `.tlmeta` on disk so resume picks up at exact offsets
            return Ok(WorkerOutcome::Paused);
        }
        if let Some(err) = first_err {
            return Err(err);
        }

        // Merge all parts into final destination file
        let mut final_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&task.filepath)
            .await
            .map_err(|e| format!("Failed to create final assembled file: {}", e))?;

        let mut merged_bytes = 0u64;
        for part in &part_paths {
            let mut part_file = File::open(part)
                .await
                .map_err(|e| format!("Failed to open part file: {}", e))?;

            merged_bytes += tokio::io::copy(&mut part_file, &mut final_file)
                .await
                .map_err(|e| format!("Failed to merge part file: {}", e))?;
        }
        final_file.flush().await.map_err(|e| e.to_string())?;

        if total_size > 0 && merged_bytes != total_size {
            return Err(format!(
                "Merged file size mismatch ({} / {} bytes)",
                merged_bytes, total_size
            ));
        }

        Self::cleanup_parts(&part_paths).await;
        let _ = tokio::fs::remove_file(&task.meta_path).await;
        Ok(WorkerOutcome::Complete)
    }

    /// Sends a GET request reusing the cached winning `HeaderProfile`.
    /// On HTTP 403, stops immediately for explicit expired-session errors and serializes fallback
    /// probing across concurrent chunks so only one probe runs instead of N × 42 requests.
    async fn send_with_403_fallback(
        client: &Client,
        task: &DownloadTask,
        effective_url: &str,
        range_header: Option<&str>,
        require_partial: bool,
    ) -> Result<reqwest::Response, String> {
        let initial_profile = task
            .cached_profile
            .read()
            .await
            .clone()
            .unwrap_or_else(|| HeaderProfile {
                user_agent: CHUNK_USER_AGENT.to_string(),
                referer: None,
                send_cookie: true,
            });

        let mut req = client.get(effective_url);
        if let Some(rv) = range_header {
            req = req.header(RANGE, rv);
        }
        req = apply_download_headers(req, &task.headers, &initial_profile);

        let resp = req.send().await.map_err(|e| format_reqwest_error(&e))?;
        if resp.status().as_u16() != 403 {
            return Ok(resp);
        }

        // Check body of the first 403 for definitive session/verification errors before probing
        let first_status = resp.status();
        let first_body = resp.text().await.unwrap_or_default();
        if is_explicit_session_error(&first_body) {
            log::warn!(
                "[downloader] Explicit session error on 403 for '{}', aborting header fallback so queue can refetch.",
                task.filename
            );
            return Err(format_http_error_from_body(first_status, &first_body));
        }

        // Serialize fallback probing across parallel chunks
        let _guard = task.profile_probe_lock.lock().await;
        if task.is_stopped() {
            return Err("paused_or_cancelled".to_string());
        }

        // Another chunk may already have discovered a working profile while we waited
        let current_profile = task.cached_profile.read().await.clone();
        if let Some(ref cp) = current_profile {
            if cp.user_agent != initial_profile.user_agent
                || cp.referer != initial_profile.referer
                || cp.send_cookie != initial_profile.send_cookie
            {
                let mut retry_req = client.get(effective_url);
                if let Some(rv) = range_header {
                    retry_req = retry_req.header(RANGE, rv);
                }
                retry_req = apply_download_headers(retry_req, &task.headers, cp);
                if let Ok(r) = retry_req.send().await {
                    let ok = if require_partial {
                        r.status().as_u16() == 206
                    } else {
                        r.status().is_success()
                    };
                    if ok {
                        return Ok(r);
                    }
                }
            }
        }

        let candidates = Self::get_candidate_referers(effective_url, &task.headers);
        let fallback_uas = [
            CHUNK_USER_AGENT,
            "Mozilla/5.0 (iPhone; CPU iPhone OS 16_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1",
        ];

        // Compact ordered fallback list (capped)
        for send_cookie in [false, true] {
            for ua in &fallback_uas {
                for ref_opt in candidates.iter().take(4) {
                    if task.is_stopped() {
                        return Err("paused_or_cancelled".to_string());
                    }
                    if *ua == initial_profile.user_agent
                        && *ref_opt == initial_profile.referer
                        && send_cookie == initial_profile.send_cookie
                    {
                        continue;
                    }
                    let candidate = HeaderProfile {
                        user_agent: (*ua).to_string(),
                        referer: ref_opt.clone(),
                        send_cookie,
                    };
                    let mut retry_req = client.get(effective_url);
                    if let Some(rv) = range_header {
                        retry_req = retry_req.header(RANGE, rv);
                    }
                    retry_req = apply_download_headers(retry_req, &task.headers, &candidate);
                    if let Ok(retry_resp) = retry_req.send().await {
                        let st = retry_resp.status();
                        let ok = if require_partial {
                            st.as_u16() == 206
                        } else {
                            st.is_success()
                        };
                        if ok {
                            *task.cached_profile.write().await = Some(candidate);
                            return Ok(retry_resp);
                        }
                        if st.as_u16() == 403 {
                            let body = retry_resp.text().await.unwrap_or_default();
                            if is_explicit_session_error(&body) {
                                return Err(format_http_error_from_body(st, &body));
                            }
                        }
                    }
                }
            }
        }

        Err(format_http_error_from_body(first_status, &first_body))
    }

    async fn write_chunk_throttled(
        file: &mut File,
        chunk: &[u8],
        task: &DownloadTask,
    ) -> Result<bool, String> {
        let mut offset = 0usize;
        while offset < chunk.len() {
            if task.is_stopped() {
                return Ok(false);
            }
            let remaining = chunk.len() - offset;
            let slice_len = task
                .global_limiter
                .effective_slice_size(remaining)
                .min(task.task_limiter.effective_slice_size(remaining));
            let slice = &chunk[offset..offset + slice_len];

            if !task
                .global_limiter
                .acquire(
                    slice.len(),
                    &task.cancel_flag,
                    &task.pause_flag,
                    &task.state_notify,
                )
                .await
            {
                return Ok(false);
            }
            if !task
                .task_limiter
                .acquire(
                    slice.len(),
                    &task.cancel_flag,
                    &task.pause_flag,
                    &task.state_notify,
                )
                .await
            {
                return Ok(false);
            }

            file.write_all(slice)
                .await
                .map_err(|e| format!("Write error: {}", e))?;
            offset += slice.len();
            task.downloaded
                .fetch_add(slice.len() as u64, Ordering::Relaxed);
        }
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    async fn download_part(
        client: Client,
        task: DownloadTask,
        effective_url: String,
        part_path: PathBuf,
        start: u64,
        end: u64,
        initial_written: u64,
        part_abort: Arc<AtomicBool>,
    ) -> Result<WorkerOutcome, String> {
        let expected_len = end.saturating_sub(start).saturating_add(1);
        let mut bytes_written: u64 = initial_written.min(expected_len);

        if bytes_written >= expected_len {
            return Ok(WorkerOutcome::Complete);
        }

        for attempt in 0..MAX_PART_ATTEMPTS {
            if task.is_stopped() || part_abort.load(Ordering::Relaxed) {
                return Ok(task.stop_outcome());
            }
            if bytes_written >= expected_len {
                return Ok(WorkerOutcome::Complete);
            }

            let current_start = start + bytes_written;
            let range_val = format!("bytes={}-{}", current_start, end);

            let resp = match Self::send_with_403_fallback(
                &client,
                &task,
                &effective_url,
                Some(&range_val),
                true,
            )
            .await
            {
                Ok(r) => r,
                Err(msg) => {
                    if task.is_stopped() {
                        return Ok(task.stop_outcome());
                    }
                    if msg.contains("403") {
                        return Err(msg);
                    }
                    if attempt + 1 < MAX_PART_ATTEMPTS {
                        let delay = retry_backoff(attempt);
                        log::warn!(
                            "[downloader] Range request failed for '{}' (attempt {}/{}, offset {}): {}. Retrying in {:?}...",
                            task.filename, attempt + 1, MAX_PART_ATTEMPTS, current_start, msg, delay
                        );
                        tokio::select! {
                            _ = tokio::time::sleep(delay) => {}
                            _ = task.state_notify.notified() => return Ok(task.stop_outcome()),
                        }
                        continue;
                    }
                    return Err(format!("Range request failed: {}", msg));
                }
            };

            let status = resp.status();
            if status.as_u16() != 206 {
                if is_transient_status(status) && attempt + 1 < MAX_PART_ATTEMPTS {
                    let delay = retry_backoff(attempt);
                    log::warn!(
                        "[downloader] Transient HTTP {} for '{}' part (attempt {}/{}). Retrying in {:?}...",
                        status, task.filename, attempt + 1, MAX_PART_ATTEMPTS, delay
                    );
                    tokio::select! {
                        _ = tokio::time::sleep(delay) => {}
                        _ = task.state_notify.notified() => return Ok(task.stop_outcome()),
                    }
                    continue;
                }
                if !status.is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(format_http_error_from_body(status, &body));
                }
                return Err(format!(
                    "Range request returned HTTP {} instead of 206 Partial Content",
                    status
                ));
            }

            let mut file = OpenOptions::new()
                .create(true)
                .write(true)
                .append(bytes_written > 0)
                .truncate(bytes_written == 0)
                .open(&part_path)
                .await
                .map_err(|e| format!("Failed to open part file: {}", e))?;

            let mut stream = resp.bytes_stream();
            let mut stream_err: Option<String> = None;

            loop {
                let next_item = tokio::select! {
                    item = stream.next() => item,
                    _ = task.state_notify.notified() => {
                        let _ = file.flush().await;
                        return Ok(task.stop_outcome());
                    }
                };

                let Some(chunk_res) = next_item else {
                    break;
                };

                match chunk_res {
                    Ok(chunk) => {
                        let remaining = expected_len.saturating_sub(bytes_written) as usize;
                        let slice = if chunk.len() > remaining {
                            &chunk[..remaining]
                        } else {
                            &chunk[..]
                        };
                        if !slice.is_empty() {
                            let cont = Self::write_chunk_throttled(&mut file, slice, &task).await?;
                            if !cont {
                                let _ = file.flush().await;
                                return Ok(task.stop_outcome());
                            }
                            bytes_written += slice.len() as u64;
                        }
                        if bytes_written >= expected_len {
                            break;
                        }
                    }
                    Err(e) => {
                        stream_err = Some(format_reqwest_error(&e));
                        break;
                    }
                }
            }

            file.flush().await.map_err(|e| e.to_string())?;

            if bytes_written >= expected_len {
                return Ok(WorkerOutcome::Complete);
            }

            if attempt + 1 < MAX_PART_ATTEMPTS {
                let delay = retry_backoff(attempt);
                log::warn!(
                    "[downloader] Part incomplete/interrupted for '{}' ({}/{} bytes, attempt {}/{}): {}. Resuming in {:?}...",
                    task.filename,
                    bytes_written,
                    expected_len,
                    attempt + 1,
                    MAX_PART_ATTEMPTS,
                    stream_err.as_deref().unwrap_or("stream closed early"),
                    delay
                );
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    _ = task.state_notify.notified() => return Ok(task.stop_outcome()),
                }
                continue;
            }

            return Err(match stream_err {
                Some(e) => format!("Read error: {}", e),
                None => format!(
                    "Incomplete chunk ({}/{} bytes received)",
                    bytes_written, expected_len
                ),
            });
        }

        Ok(WorkerOutcome::Complete)
    }

    /// Single stream download writing to a `.part` temp file, with Range resume & throttling.
    async fn download_single_stream(
        client: &Client,
        task: &DownloadTask,
        effective_url: &str,
        supports_range: bool,
        speed_baseline: &AtomicU64,
    ) -> Result<WorkerOutcome, String> {
        let part_path = single_part_file_path(&task.filepath, &task.task_key);
        let mut bytes_written: u64 = if supports_range {
            file_len_sync(&part_path)
        } else {
            0
        };
        task.downloaded.store(bytes_written, Ordering::Relaxed);
        speed_baseline.store(bytes_written, Ordering::Relaxed);

        for attempt in 0..MAX_STREAM_ATTEMPTS {
            if task.is_stopped() {
                return Ok(task.stop_outcome());
            }

            let range_header = if bytes_written > 0 {
                Some(format!("bytes={}-", bytes_written))
            } else {
                None
            };

            let resp = match Self::send_with_403_fallback(
                client,
                task,
                effective_url,
                range_header.as_deref(),
                false,
            )
            .await
            {
                Ok(r) => r,
                Err(msg) => {
                    if task.is_stopped() {
                        return Ok(task.stop_outcome());
                    }
                    if msg.contains("403") {
                        return Err(msg);
                    }
                    if attempt + 1 < MAX_STREAM_ATTEMPTS {
                        let delay = retry_backoff(attempt);
                        log::warn!(
                            "[downloader] Stream request failed for '{}' (attempt {}/{}): {}. Retrying in {:?}...",
                            task.filename, attempt + 1, MAX_STREAM_ATTEMPTS, msg, delay
                        );
                        tokio::select! {
                            _ = tokio::time::sleep(delay) => {}
                            _ = task.state_notify.notified() => return Ok(task.stop_outcome()),
                        }
                        continue;
                    }
                    return Err(format!("Request failed: {}", msg));
                }
            };

            let status = resp.status();
            if !status.is_success() {
                if is_transient_status(status) && attempt + 1 < MAX_STREAM_ATTEMPTS {
                    let delay = retry_backoff(attempt);
                    log::warn!(
                        "[downloader] Stream transient HTTP {} for '{}' (attempt {}/{}). Retrying in {:?}...",
                        status, task.filename, attempt + 1, MAX_STREAM_ATTEMPTS, delay
                    );
                    tokio::select! {
                        _ = tokio::time::sleep(delay) => {}
                        _ = task.state_notify.notified() => return Ok(task.stop_outcome()),
                    }
                    continue;
                }
                let body = resp.text().await.unwrap_or_default();
                return Err(format_http_error_from_body(status, &body));
            }

            // If resuming but server ignored Range and returned 200 OK, restart cleanly from 0
            let resuming = bytes_written > 0 && status.as_u16() == 206;
            if bytes_written > 0 && !resuming {
                task.downloaded.store(0, Ordering::Relaxed);
                speed_baseline.store(0, Ordering::Relaxed);
                bytes_written = 0;
            }
            if task.total_size.load(Ordering::Relaxed) == 0 {
                if let Some(cl) = resp.content_length() {
                    task.total_size
                        .store(bytes_written.saturating_add(cl), Ordering::SeqCst);
                }
            }

            let mut file = OpenOptions::new()
                .create(true)
                .write(true)
                .append(resuming)
                .truncate(!resuming)
                .open(&part_path)
                .await
                .map_err(|e| format!("Failed to open output file: {}", e))?;

            let mut stream = resp.bytes_stream();
            let mut stream_err: Option<String> = None;

            loop {
                let next_item = tokio::select! {
                    item = stream.next() => item,
                    _ = task.state_notify.notified() => {
                        let _ = file.flush().await;
                        return Ok(task.stop_outcome());
                    }
                };

                let Some(chunk_res) = next_item else {
                    break;
                };

                match chunk_res {
                    Ok(chunk) => {
                        let cont = Self::write_chunk_throttled(&mut file, &chunk, task).await?;
                        if !cont {
                            let _ = file.flush().await;
                            return Ok(task.stop_outcome());
                        }
                        bytes_written += chunk.len() as u64;
                    }
                    Err(e) => {
                        stream_err = Some(format_reqwest_error(&e));
                        break;
                    }
                }
            }

            file.flush().await.map_err(|e| e.to_string())?;

            if let Some(err_msg) = stream_err {
                if attempt + 1 < MAX_STREAM_ATTEMPTS {
                    let delay = retry_backoff(attempt);
                    log::warn!(
                        "[downloader] Stream interrupted for '{}' at {} bytes (attempt {}/{}): {}. Retrying in {:?}...",
                        task.filename, bytes_written, attempt + 1, MAX_STREAM_ATTEMPTS, err_msg, delay
                    );
                    tokio::select! {
                        _ = tokio::time::sleep(delay) => {}
                        _ = task.state_notify.notified() => return Ok(task.stop_outcome()),
                    }
                    continue;
                }
                return Err(format!("Chunk error: {}", err_msg));
            }

            // Atomically move completed `.part` file into final destination path
            drop(file);
            if tokio::fs::rename(&part_path, &task.filepath).await.is_err() {
                tokio::fs::copy(&part_path, &task.filepath)
                    .await
                    .map_err(|e| format!("Failed to finalize downloaded file: {}", e))?;
                let _ = tokio::fs::remove_file(&part_path).await;
            }
            let _ = tokio::fs::remove_file(&task.meta_path).await;
            return Ok(WorkerOutcome::Complete);
        }

        Ok(WorkerOutcome::Complete)
    }

    async fn cleanup_parts(paths: &[PathBuf]) {
        for p in paths {
            let _ = tokio::fs::remove_file(p).await;
        }
    }

    pub async fn get_status(&self, gid: &str) -> Result<DownloadInfo, String> {
        let task = {
            let map = self.tasks.read().await;
            map.get(gid)
                .cloned()
                .ok_or_else(|| "Download not found".to_string())?
        };
        Ok(task.to_info().await)
    }

    pub async fn pause_download(&self, gid: &str) -> Result<String, String> {
        let task = {
            let map = self.tasks.read().await;
            map.get(gid)
                .cloned()
                .ok_or_else(|| "Download not found".to_string())?
        };
        let status = task.status.read().await.clone();
        if status == DownloadStatus::Complete || status == DownloadStatus::Removed {
            return Ok(gid.to_string());
        }

        task.pause_flag.store(true, Ordering::Relaxed);
        task.speed.store(0, Ordering::Relaxed);
        *task.status.write().await = DownloadStatus::Paused;
        task.state_notify.notify_waiters();
        self.emit_single_task(&task).await;
        Ok(gid.to_string())
    }

    pub async fn resume_download(&self, gid: &str) -> Result<String, String> {
        let task = {
            let map = self.tasks.read().await;
            map.get(gid)
                .cloned()
                .ok_or_else(|| "Download not found".to_string())?
        };

        let status = task.status.read().await.clone();
        if status != DownloadStatus::Paused && status != DownloadStatus::Error {
            return Ok(gid.to_string());
        }

        // Wait for the previous worker handle to finish flushing before respawning
        if let Some(prev_handle) = task.worker_handle.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(3), prev_handle).await;
        }

        task.pause_flag.store(false, Ordering::Relaxed);
        task.cancel_flag.store(false, Ordering::Relaxed);
        *task.error_message.write().await = None;
        *task.status.write().await = DownloadStatus::Active;
        self.emit_single_task(&task).await;
        self.spawn_worker(task).await;
        Ok(gid.to_string())
    }

    pub async fn cancel_download(&self, gid: &str) -> Result<String, String> {
        let maybe_task = {
            let mut map = self.tasks.write().await;
            map.remove(gid)
        };
        if let Some(task) = maybe_task {
            let was_complete = *task.status.read().await == DownloadStatus::Complete;
            task.cancel_flag.store(true, Ordering::Relaxed);
            task.speed.store(0, Ordering::Relaxed);
            *task.status.write().await = DownloadStatus::Removed;
            task.state_notify.notify_waiters();

            if let Some(handle) = task.worker_handle.lock().await.take() {
                let handle_abort = handle.abort_handle();
                if tokio::time::timeout(Duration::from_secs(2), handle)
                    .await
                    .is_err()
                {
                    handle_abort.abort();
                }
            }

            Self::cleanup_task_artifacts(
                &task.filepath,
                &task.task_key,
                &task.meta_path,
                task.last_chunk_count.load(Ordering::Relaxed) as usize,
            )
            .await;

            if !was_complete {
                let _ = tokio::fs::remove_file(&task.filepath).await;
            }
            self.emit_single_task(&task).await;
        }
        Ok(gid.to_string())
    }

    /// Removes finished/errored tasks from in-memory tracking so memory stays bounded.
    pub async fn clear_finished_downloads(&self) -> usize {
        let mut map = self.tasks.write().await;
        let before = map.len();
        let mut to_remove = Vec::new();
        for (gid, task) in map.iter() {
            let st = task.status.read().await.clone();
            if matches!(
                st,
                DownloadStatus::Complete | DownloadStatus::Error | DownloadStatus::Removed
            ) {
                to_remove.push(gid.clone());
            }
        }
        for gid in to_remove {
            map.remove(&gid);
        }
        before - map.len()
    }

    pub async fn cancel_all(&self) {
        let tasks: Vec<DownloadTask> = {
            let mut map = self.tasks.write().await;
            map.drain().map(|(_, t)| t).collect()
        };
        for task in tasks {
            task.cancel_flag.store(true, Ordering::Relaxed);
            task.state_notify.notify_waiters();
            if let Some(handle) = task.worker_handle.lock().await.take() {
                handle.abort();
            }
        }
    }

    pub async fn get_all_downloads(&self) -> Result<Vec<DownloadInfo>, String> {
        let tasks: Vec<DownloadTask> = {
            let map = self.tasks.read().await;
            map.values().cloned().collect()
        };
        let mut list = Vec::with_capacity(tasks.len());
        for task in &tasks {
            list.push(task.to_info().await);
        }
        Ok(list)
    }

    fn extract_filename_from_url(url: &str) -> String {
        if let Ok(parsed) = url::Url::parse(url) {
            if let Some(mut segments) = parsed.path_segments() {
                if let Some(last) = segments.next_back() {
                    let decoded = urlencoding::decode(last).unwrap_or_default().to_string();
                    if !decoded.trim().is_empty() {
                        return decoded;
                    }
                }
            }
        }
        format!(
            "terabox_download_{}.bin",
            uuid::Uuid::new_v4()
                .to_string()
                .chars()
                .take(8)
                .collect::<String>()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_file_paths_do_not_collide_across_extensions_or_tasks() {
        let p_mp4 = PathBuf::from("/downloads/clip.mp4");
        let p_mkv = PathBuf::from("/downloads/clip.mkv");
        let k1 = short_task_key("fs_1");
        let k2 = short_task_key("fs_2");

        assert_ne!(part_file_path(&p_mp4, &k1, 0), part_file_path(&p_mkv, &k2, 0));
        assert_ne!(part_file_path(&p_mp4, &k1, 0), part_file_path(&p_mp4, &k2, 0));
        assert!(part_file_path(&p_mp4, &k1, 3)
            .to_string_lossy()
            .ends_with(".part3"));
        assert!(part_file_path(&p_mp4, &k1, 3)
            .to_string_lossy()
            .contains("clip.mp4."));
    }

    #[test]
    fn chunk_range_covers_entire_file_without_gaps_or_overlap() {
        let total = 10_000_003u64;
        let count = 7usize;
        let mut expected_start = 0u64;
        for i in 0..count {
            let (s, e) = chunk_range(total, count, i);
            assert_eq!(s, expected_start);
            assert!(e >= s);
            expected_start = e + 1;
        }
        assert_eq!(expected_start, total);
    }

    #[test]
    fn explicit_session_error_detection() {
        assert!(is_explicit_session_error(r#"{"errno":31045,"errmsg":"user not exists"}"#));
        assert!(is_explicit_session_error("need verify_v2"));
        assert!(!is_explicit_session_error("temporary edge block"));
    }

    #[test]
    fn resume_meta_round_trip() {
        let meta = ResumeMeta {
            total_size: 42_000_000,
            chunk_count: 8,
            supports_range: true,
            final_path: "/tmp/video.mp4".to_string(),
        };
        let json = serde_json::to_string(&meta).unwrap();
        let decoded: ResumeMeta = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, meta);
    }

    // ============ End-to-End Local HTTP Server Integration Tests ============

    async fn spawn_mock_http_server(
        payload: Arc<Vec<u8>>,
        delay_per_chunk_ms: u64,
        force_403_body: Option<&'static str>,
    ) -> (String, Arc<AtomicU64>, Arc<Mutex<Vec<String>>>, JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let req_count = Arc::new(AtomicU64::new(0));
        let ranges_seen = Arc::new(Mutex::new(Vec::<String>::new()));

        let req_count_c = req_count.clone();
        let ranges_c = ranges_seen.clone();

        let handle = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let payload = payload.clone();
                let req_count_c = req_count_c.clone();
                let ranges_c = ranges_c.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = match socket.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    req_count_c.fetch_add(1, Ordering::SeqCst);
                    let req_text = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req_text.lines().next().unwrap_or("");
                    let is_head = first_line.starts_with("HEAD ");

                    let range_header = req_text.lines().find_map(|line| {
                        let lower = line.to_ascii_lowercase();
                        if lower.starts_with("range:") {
                            Some(line.split_once(':')?.1.trim().to_string())
                        } else {
                            None
                        }
                    });
                    if let Some(ref rh) = range_header {
                        ranges_c.lock().await.push(rh.clone());
                    }

                    if let Some(body) = force_403_body {
                        let resp = format!(
                            "HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = socket.write_all(resp.as_bytes()).await;
                        return;
                    }

                    let total = payload.len();
                    if let Some(rh) = range_header.and_then(|r| r.strip_prefix("bytes=").map(str::to_string)) {
                        let (s_str, e_str) = rh.split_once('-').unwrap_or(("0", ""));
                        let start: usize = s_str.parse().unwrap_or(0).min(total.saturating_sub(1));
                        let end: usize = if e_str.is_empty() {
                            total.saturating_sub(1)
                        } else {
                            e_str.parse().unwrap_or(total.saturating_sub(1)).min(total.saturating_sub(1))
                        };
                        let slice = &payload[start..=end];
                        let header = format!(
                            "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            start, end, total, slice.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        if !is_head {
                            for piece in slice.chunks(32 * 1024) {
                                if delay_per_chunk_ms > 0 {
                                    tokio::time::sleep(Duration::from_millis(delay_per_chunk_ms)).await;
                                }
                                if socket.write_all(piece).await.is_err() {
                                    break;
                                }
                            }
                        }
                    } else {
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            total
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        if !is_head {
                            for piece in payload.chunks(32 * 1024) {
                                if delay_per_chunk_ms > 0 {
                                    tokio::time::sleep(Duration::from_millis(delay_per_chunk_ms)).await;
                                }
                                if socket.write_all(piece).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                });
            }
        });

        (format!("http://{}/sample.bin", addr), req_count, ranges_seen, handle)
    }

    async fn wait_for_terminal(mgr: &DownloadManager, gid: &str) -> DownloadInfo {
        for _ in 0..200 {
            let info = mgr.get_status(gid).await.unwrap();
            if matches!(
                info.status,
                DownloadStatus::Complete | DownloadStatus::Error | DownloadStatus::Removed
            ) {
                return info;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        mgr.get_status(gid).await.unwrap()
    }

    #[tokio::test]
    async fn e2e_chunked_download_and_collision_auto_rename() {
        // 2.5 MB deterministic payload triggers multi-chunk path (>2MB)
        let payload: Arc<Vec<u8>> = Arc::new((0..2_500_000usize).map(|i| (i % 251) as u8).collect());
        let (url, _, _, server) = spawn_mock_http_server(payload.clone(), 0, None).await;

        let dir = std::env::temp_dir().join(format!("teralace_e2e_chunked_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let mgr = DownloadManager::new_for_test();
        let gid1 = mgr
            .add_download(
                &url,
                Some(DownloadOptions {
                    dir: Some(dir.to_string_lossy().to_string()),
                    out: Some("movie:test?.bin".to_string()), // verifies Windows sanitization too
                    max_connections: Some(4),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();

        let info1 = wait_for_terminal(&mgr, &gid1).await;
        assert_eq!(info1.status, DownloadStatus::Complete, "err: {:?}", info1.error_message);
        let p1 = PathBuf::from(info1.file_path.unwrap());
        assert_eq!(p1.file_name().unwrap().to_str().unwrap(), "movie_test_.bin");
        assert_eq!(std::fs::read(&p1).unwrap(), *payload);

        // Verify no leftover `.partN` or `.tlmeta` artifacts remain
        let leftover: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                n.contains(".part") || n.ends_with(".tlmeta")
            })
            .collect();
        assert!(leftover.is_empty(), "leftover temp files: {:?}", leftover);

        // Second download with same filename auto-renames instead of overwriting
        let gid2 = mgr
            .add_download(
                &url,
                Some(DownloadOptions {
                    dir: Some(dir.to_string_lossy().to_string()),
                    out: Some("movie:test?.bin".to_string()),
                    max_connections: Some(4),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
        let info2 = wait_for_terminal(&mgr, &gid2).await;
        assert_eq!(info2.status, DownloadStatus::Complete);
        let p2 = PathBuf::from(info2.file_path.unwrap());
        assert_eq!(p2.file_name().unwrap().to_str().unwrap(), "movie_test_ (1).bin");
        assert_eq!(std::fs::read(&p2).unwrap(), *payload);

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn e2e_pause_resume_and_cross_restart_disk_resume() {
        // 512 KB single-stream payload with slight delay so we can pause mid-transfer
        let payload: Arc<Vec<u8>> = Arc::new((0..(512 * 1024usize)).map(|i| (i % 199) as u8).collect());
        let (url, _, ranges_seen, server) = spawn_mock_http_server(payload.clone(), 20, None).await;

        let dir = std::env::temp_dir().join(format!("teralace_e2e_resume_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let mgr = DownloadManager::new_for_test();
        let gid = mgr
            .add_download(
                &url,
                Some(DownloadOptions {
                    dir: Some(dir.to_string_lossy().to_string()),
                    out: Some("resumable.bin".to_string()),
                    resume_key: Some("fs-resume-42".to_string()),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();

        // Wait until some bytes are written, then pause
        for _ in 0..80 {
            let st = mgr.get_status(&gid).await.unwrap();
            if st.downloaded >= 64 * 1024 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        mgr.pause_download(&gid).await.unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;

        let paused_st = mgr.get_status(&gid).await.unwrap();
        assert_eq!(paused_st.status, DownloadStatus::Paused);
        assert!(paused_st.downloaded > 0 && paused_st.downloaded < payload.len() as u64);

        // Simulate app restart: fresh DownloadManager with same `resume_key`
        let mgr2 = DownloadManager::new_for_test();
        let gid2 = mgr2
            .add_download(
                &url,
                Some(DownloadOptions {
                    dir: Some(dir.to_string_lossy().to_string()),
                    out: Some("resumable.bin".to_string()),
                    resume_key: Some("fs-resume-42".to_string()),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();

        let done = wait_for_terminal(&mgr2, &gid2).await;
        assert_eq!(done.status, DownloadStatus::Complete, "err: {:?}", done.error_message);
        let final_path = PathBuf::from(done.file_path.unwrap());
        assert_eq!(final_path.file_name().unwrap().to_str().unwrap(), "resumable.bin");
        assert_eq!(std::fs::read(&final_path).unwrap(), *payload);

        // Confirm the resumed request used a non-zero Range offset
        let ranges = ranges_seen.lock().await;
        assert!(
            ranges.iter().any(|r| r.starts_with("bytes=") && !r.starts_with("bytes=0-")),
            "expected non-zero Range resume header, saw: {:?}",
            *ranges
        );

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn e2e_403_session_error_fails_fast_without_amplification() {
        let payload = Arc::new(vec![0u8; 64]);
        let (url, req_count, _, server) = spawn_mock_http_server(
            payload,
            0,
            Some(r#"{"errno":31045,"errmsg":"user not exists"}"#),
        )
        .await;

        let dir = std::env::temp_dir().join(format!("teralace_e2e_403_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let mgr = DownloadManager::new_for_test();
        let gid = mgr
            .add_download(
                &url,
                Some(DownloadOptions {
                    dir: Some(dir.to_string_lossy().to_string()),
                    out: Some("blocked.bin".to_string()),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();

        let info = wait_for_terminal(&mgr, &gid).await;
        assert_eq!(info.status, DownloadStatus::Error);
        assert!(
            info.error_message
                .as_deref()
                .unwrap_or("")
                .contains("ndus"),
            "unexpected error: {:?}",
            info.error_message
        );
        // Probe + 1 GET request should be small (< 20), far below the old 42x-per-chunk storm
        assert!(
            req_count.load(Ordering::SeqCst) < 20,
            "too many requests on explicit 31045 error: {}",
            req_count.load(Ordering::SeqCst)
        );

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn e2e_bandwidth_limit_throttles_download_speed() {
        let payload = Arc::new(vec![7u8; 96 * 1024]); // 96 KB
        let (url, _, _, server) = spawn_mock_http_server(payload.clone(), 0, None).await;

        let dir = std::env::temp_dir().join(format!("teralace_e2e_bw_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let mgr = DownloadManager::new_for_test();
        mgr.set_bandwidth_limits(200, 0).await; // 200 KB/s => 96 KB should take ~480ms

        let start = std::time::Instant::now();
        let gid = mgr
            .add_download(
                &url,
                Some(DownloadOptions {
                    dir: Some(dir.to_string_lossy().to_string()),
                    out: Some("throttled.bin".to_string()),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();

        let info = wait_for_terminal(&mgr, &gid).await;
        let elapsed = start.elapsed();
        assert_eq!(info.status, DownloadStatus::Complete);
        assert!(
            elapsed >= Duration::from_millis(300),
            "expected throttling >= 300ms, completed in {:?}",
            elapsed
        );

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
