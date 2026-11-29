use std::error::Error as StdError;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use futures_util::future::join_all;
use tokio::sync::RwLock;
use crate::terabox::types::{ApiEndpointConfig, EndpointHealthInfo};

const CIRCUIT_THRESHOLD: u32 = 5;       // 5 consecutive failures to open circuit
const CIRCUIT_COOLDOWN_SECS: u64 = 120; // 120 seconds cooldown window
const PING_TIMEOUT_SECS: u64 = 5;
const PING_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";

fn normalize_endpoint_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

/// Formats a reqwest/IO error including its root cause chain for clearer diagnostics.
fn format_ping_error(err: &reqwest::Error) -> String {
    let mut deepest: Option<String> = None;
    let mut source = err.source();
    while let Some(s) = source {
        let msg = s.to_string();
        if !msg.is_empty() {
            deepest = Some(msg);
        }
        source = s.source();
    }

    if err.is_timeout() {
        format!("Request timed out ({}s)", PING_TIMEOUT_SECS)
    } else if err.is_connect() {
        match deepest {
            Some(cause) => format!("Connection failed ({})", cause),
            None => "Connection failed / DNS unresolved".to_string(),
        }
    } else {
        match deepest {
            Some(cause) => format!("Unreachable ({})", cause),
            None => format!("Unreachable: {}", err),
        }
    }
}

#[derive(Debug, Clone)]
pub struct InternalEndpoint {
    pub id: String,
    pub name: String,
    pub url: String,
    pub token: Option<String>,
    pub enabled: bool,
    pub consecutive_fails: u32,
    pub success_count: u64,
    pub failure_count: u64,
    pub total_requests: u64,
    pub total_latency_ms: u64,
    pub circuit_open_until: Option<Instant>,
    pub is_offline: bool,
    pub last_error: Option<String>,
}

impl InternalEndpoint {
    pub fn new(cfg: &ApiEndpointConfig) -> Self {
        Self {
            id: cfg.id.clone(),
            name: cfg.name.clone(),
            url: normalize_endpoint_url(&cfg.url),
            token: cfg.token.clone(),
            enabled: cfg.enabled,
            consecutive_fails: 0,
            success_count: 0,
            failure_count: 0,
            total_requests: 0,
            total_latency_ms: 0,
            circuit_open_until: None,
            is_offline: false,
            last_error: None,
        }
    }

    pub fn is_circuit_open(&self) -> bool {
        if let Some(until) = self.circuit_open_until {
            Instant::now() < until
        } else {
            false
        }
    }

    pub fn is_available(&self) -> bool {
        self.enabled && !self.is_circuit_open() && !self.is_offline
    }

    pub fn circuit_remaining_secs(&self) -> u64 {
        if let Some(until) = self.circuit_open_until {
            let now = Instant::now();
            if now < until {
                return (until - now).as_secs();
            }
        }
        0
    }

    pub fn build_request_url(&self, target_url: &str) -> String {
        let encoded_target = urlencoding::encode(target_url);
        if let Some(token) = &self.token {
            if !token.is_empty() {
                return format!("{}?authkey={}&url={}", self.url, token, encoded_target);
            }
        }
        format!("{}?url={}", self.url, encoded_target)
    }
}

pub struct LoadBalancer {
    endpoints: Arc<RwLock<Vec<InternalEndpoint>>>,
    round_robin_index: AtomicUsize,
}

impl LoadBalancer {
    pub fn new(configs: &[ApiEndpointConfig]) -> Self {
        let endpoints: Vec<InternalEndpoint> = configs.iter().map(InternalEndpoint::new).collect();
        Self {
            endpoints: Arc::new(RwLock::new(endpoints)),
            round_robin_index: AtomicUsize::new(0),
        }
    }

    /// Update the endpoints list dynamically from user settings
    pub async fn update_endpoints(&self, configs: &[ApiEndpointConfig]) {
        let mut list = self.endpoints.write().await;
        let new_list = Self::merge_configs(&list, configs);
        *list = new_list;
    }

    fn merge_configs(existing_list: &[InternalEndpoint], configs: &[ApiEndpointConfig]) -> Vec<InternalEndpoint> {
        let mut new_list = Vec::with_capacity(configs.len());
        for cfg in configs {
            let normalized_url = normalize_endpoint_url(&cfg.url);
            if let Some(existing) = existing_list.iter().find(|e| e.id == cfg.id) {
                let target_changed = existing.url != normalized_url || existing.token != cfg.token;
                if target_changed {
                    new_list.push(InternalEndpoint::new(cfg));
                } else {
                    let mut updated = existing.clone();
                    updated.name = cfg.name.clone();
                    updated.enabled = cfg.enabled;
                    if !cfg.enabled {
                        updated.is_offline = false;
                        updated.last_error = None;
                    }
                    new_list.push(updated);
                }
            } else {
                new_list.push(InternalEndpoint::new(cfg));
            }
        }
        new_list
    }

    async fn probe_one(client: &reqwest::Client, url: String) -> (Result<u16, String>, u64) {
        let req = client
            .get(&url)
            .timeout(Duration::from_secs(PING_TIMEOUT_SECS))
            .header(reqwest::header::USER_AGENT, PING_USER_AGENT);

        let start = Instant::now();
        let result = req.send().await;
        let latency = start.elapsed().as_millis() as u64;

        match result {
            Ok(resp) => (Ok(resp.status().as_u16()), latency),
            Err(err) => (Err(format_ping_error(&err)), latency),
        }
    }

    fn apply_probe_result(target: &mut InternalEndpoint, probe: Result<u16, String>, latency: u64) {
        match probe {
            Ok(status) => {
                if status >= 500 {
                    target.is_offline = true;
                    target.last_error = Some(format!("HTTP {}", status));
                    target.failure_count += 1;
                    target.total_requests += 1;
                } else {
                    // Status < 500 indicates server is online and responding (even 404/401)
                    target.is_offline = false;
                    target.last_error = None;
                    target.circuit_open_until = None;
                    target.consecutive_fails = 0;
                    if target.total_latency_ms == 0 {
                        target.total_latency_ms = latency;
                        target.success_count = 1;
                        target.total_requests = 1;
                    }
                }
            }
            Err(reason) => {
                target.is_offline = true;
                target.last_error = Some(reason.clone());
                target.failure_count += 1;
                target.total_requests += 1;
                target.consecutive_fails += 1;
                if target.consecutive_fails >= CIRCUIT_THRESHOLD {
                    target.circuit_open_until = Some(Instant::now() + Duration::from_secs(CIRCUIT_COOLDOWN_SECS));
                }
                log::warn!("[LoadBalancer] Endpoint '{}' is offline: {}", target.name, reason);
            }
        }
    }

    async fn probe_snapshot(client: &reqwest::Client, endpoints: &mut [InternalEndpoint]) {
        let targets: Vec<(usize, String)> = endpoints
            .iter()
            .enumerate()
            .filter(|(_, ep)| ep.enabled)
            .map(|(idx, ep)| (idx, ep.url.clone()))
            .collect();

        let results = join_all(targets.into_iter().map(|(idx, url)| async move {
            let (probe, latency) = Self::probe_one(client, url).await;
            (idx, probe, latency)
        }))
        .await;

        for (idx, probe, latency) in results {
            if let Some(target) = endpoints.get_mut(idx) {
                Self::apply_probe_result(target, probe, latency);
            }
        }
    }

    /// Actively probe all configured endpoints concurrently and update stored health state
    pub async fn ping_all_endpoints(&self, client: &reqwest::Client) -> Vec<EndpointHealthInfo> {
        let mut snapshot = {
            let list = self.endpoints.read().await;
            list.clone()
        };

        Self::probe_snapshot(client, &mut snapshot).await;

        {
            let mut list = self.endpoints.write().await;
            for probed in snapshot {
                if let Some(target) = list.iter_mut().find(|e| e.id == probed.id && e.url == probed.url) {
                    *target = probed;
                }
            }
        }

        self.get_health_stats().await
    }

    /// Probe a caller-supplied list of endpoints without overwriting saved balancer state
    pub async fn probe_endpoints_list(
        &self,
        client: &reqwest::Client,
        configs: &[ApiEndpointConfig],
    ) -> Vec<EndpointHealthInfo> {
        let mut snapshot = {
            let list = self.endpoints.read().await;
            Self::merge_configs(&list, configs)
        };

        Self::probe_snapshot(client, &mut snapshot).await;

        snapshot.iter().map(Self::to_health_info).collect()
    }

    /// Select next available healthy endpoint using round-robin
    pub async fn next_endpoint(&self) -> Option<InternalEndpoint> {
        let list = self.endpoints.read().await;
        if list.is_empty() {
            return None;
        }

        let total = list.len();
        let start_idx = self.round_robin_index.fetch_add(1, Ordering::Relaxed);

        for i in 0..total {
            let idx = (start_idx + i) % total;
            let ep = &list[idx];
            if ep.is_available() {
                return Some(ep.clone());
            }
        }

        None
    }

    /// Report a successful API request and record latency
    pub async fn report_success(&self, endpoint_id: &str, latency_ms: u64) {
        let mut list = self.endpoints.write().await;
        if let Some(ep) = list.iter_mut().find(|e| e.id == endpoint_id) {
            ep.success_count += 1;
            ep.total_requests += 1;
            ep.consecutive_fails = 0;
            ep.total_latency_ms += latency_ms;
            ep.circuit_open_until = None; // Reset circuit on success
        }
    }

    /// Report an API failure and trip circuit breaker if threshold reached
    pub async fn report_failure(&self, endpoint_id: &str) {
        let mut list = self.endpoints.write().await;
        if let Some(ep) = list.iter_mut().find(|e| e.id == endpoint_id) {
            ep.failure_count += 1;
            ep.total_requests += 1;
            ep.consecutive_fails += 1;

            if ep.consecutive_fails >= CIRCUIT_THRESHOLD {
                let cooldown = Duration::from_secs(CIRCUIT_COOLDOWN_SECS);
                ep.circuit_open_until = Some(Instant::now() + cooldown);
                log::warn!(
                    "[CircuitBreaker] Opened for endpoint '{}' ({} consecutive failures, cool down {}s)",
                    ep.name, ep.consecutive_fails, CIRCUIT_COOLDOWN_SECS
                );
            }
        }
    }

    fn to_health_info(ep: &InternalEndpoint) -> EndpointHealthInfo {
        let total = ep.total_requests;
        let success_rate = if total == 0 {
            "100.0%".to_string()
        } else {
            format!("{:.1}%", (ep.success_count as f64 / total as f64) * 100.0)
        };

        let avg_latency = if ep.success_count == 0 {
            0
        } else {
            ep.total_latency_ms / ep.success_count
        };

        let circuit_open = ep.is_circuit_open();
        EndpointHealthInfo {
            id: ep.id.clone(),
            name: ep.name.clone(),
            healthy: ep.enabled && !circuit_open && !ep.is_offline,
            is_offline: ep.is_offline,
            last_error: ep.last_error.clone(),
            success_count: ep.success_count,
            failure_count: ep.failure_count,
            total_requests: ep.total_requests,
            success_rate,
            avg_latency_ms: avg_latency,
            circuit_open,
            circuit_remaining_s: ep.circuit_remaining_secs(),
        }
    }

    /// Returns health statistics for all endpoints (for Settings UI)
    pub async fn get_health_stats(&self) -> Vec<EndpointHealthInfo> {
        let list = self.endpoints.read().await;
        list.iter().map(Self::to_health_info).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_ep(id: &str, url: &str, enabled: bool) -> ApiEndpointConfig {
        ApiEndpointConfig {
            id: id.to_string(),
            name: format!("EP {}", id),
            url: url.to_string(),
            token: None,
            enabled,
        }
    }

    #[tokio::test]
    async fn update_endpoints_resets_offline_when_url_changes() {
        let lb = LoadBalancer::new(&[sample_ep("a", "https://example.com/", true)]);
        {
            let mut list = lb.endpoints.write().await;
            list[0].is_offline = true;
            list[0].last_error = Some("Connection failed".to_string());
            list[0].failure_count = 2;
        }

        // Same URL keeps offline state
        lb.update_endpoints(&[sample_ep("a", "https://example.com", true)]).await;
        let stats_same = lb.get_health_stats().await;
        assert!(stats_same[0].is_offline);
        assert_eq!(stats_same[0].failure_count, 2);

        // Changed URL resets offline state
        lb.update_endpoints(&[sample_ep("a", "https://other.example.com/", true)]).await;
        let stats_changed = lb.get_health_stats().await;
        assert!(!stats_changed[0].is_offline);
        assert_eq!(stats_changed[0].last_error, None);
        assert_eq!(stats_changed[0].failure_count, 0);
    }

    #[tokio::test]
    async fn disabling_endpoint_clears_offline_and_marks_unhealthy() {
        let lb = LoadBalancer::new(&[sample_ep("a", "https://example.com/", true)]);
        {
            let mut list = lb.endpoints.write().await;
            list[0].is_offline = true;
            list[0].last_error = Some("HTTP 502".to_string());
        }

        lb.update_endpoints(&[sample_ep("a", "https://example.com/", false)]).await;
        let stats = lb.get_health_stats().await;
        assert!(!stats[0].healthy);
        assert!(!stats[0].is_offline);
        assert_eq!(stats[0].last_error, None);
    }
}
