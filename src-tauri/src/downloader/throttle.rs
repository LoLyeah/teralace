use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Notify};

const MAX_SLICE_BYTES: usize = 32 * 1024;

/// Token-bucket-style async bandwidth limiter. A limit of `0` disables throttling.
pub struct BandwidthLimiter {
    rate_bytes_per_sec: AtomicU64,
    next_allowed: Mutex<Instant>,
}

impl BandwidthLimiter {
    pub fn new(limit_kb_per_sec: u64) -> Self {
        Self {
            rate_bytes_per_sec: AtomicU64::new(limit_kb_per_sec.saturating_mul(1024)),
            next_allowed: Mutex::new(Instant::now()),
        }
    }

    pub fn set_limit_kb_per_sec(&self, limit_kb_per_sec: u64) {
        self.rate_bytes_per_sec
            .store(limit_kb_per_sec.saturating_mul(1024), Ordering::Relaxed);
    }

    #[allow(dead_code)]
    pub fn limit_kb_per_sec(&self) -> u64 {
        self.rate_bytes_per_sec.load(Ordering::Relaxed) / 1024
    }

    /// Waits for bandwidth budget for `bytes`. Returns `false` if paused or cancelled while waiting.
    pub async fn acquire(
        &self,
        bytes: usize,
        cancel_flag: &AtomicBool,
        pause_flag: &AtomicBool,
        state_notify: &Notify,
    ) -> bool {
        let rate = self.rate_bytes_per_sec.load(Ordering::Relaxed);
        if rate == 0 || bytes == 0 {
            return !cancel_flag.load(Ordering::Relaxed) && !pause_flag.load(Ordering::Relaxed);
        }

        let wait_duration = {
            let mut next = self.next_allowed.lock().await;
            let now = Instant::now();
            let base = if *next > now { *next } else { now };
            let slice_duration =
                Duration::from_secs_f64((bytes as f64) / (rate as f64)).min(Duration::from_secs(2));
            let scheduled = base + slice_duration;
            // Prevent unbounded drift after idle or rate changes
            *next = scheduled.min(now + Duration::from_secs(2));
            scheduled.saturating_duration_since(now)
        };

        if wait_duration.is_zero() {
            return !cancel_flag.load(Ordering::Relaxed) && !pause_flag.load(Ordering::Relaxed);
        }

        tokio::select! {
            _ = tokio::time::sleep(wait_duration) => {
                !cancel_flag.load(Ordering::Relaxed) && !pause_flag.load(Ordering::Relaxed)
            }
            _ = state_notify.notified() => {
                false
            }
        }
    }

    /// Recommended sub-chunk size so throttling sleeps remain responsive at low caps.
    pub fn effective_slice_size(&self, total_len: usize) -> usize {
        if self.rate_bytes_per_sec.load(Ordering::Relaxed) == 0 {
            total_len
        } else {
            total_len.min(MAX_SLICE_BYTES)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unlimited_limiter_returns_immediately() {
        let limiter = BandwidthLimiter::new(0);
        let cancel = AtomicBool::new(false);
        let pause = AtomicBool::new(false);
        let notify = Notify::new();

        let start = Instant::now();
        assert!(limiter.acquire(1024 * 1024, &cancel, &pause, &notify).await);
        assert!(start.elapsed() < Duration::from_millis(50));
    }

    #[tokio::test]
    async fn limited_limiter_paces_bytes_and_interrupts_on_notify() {
        let limiter = BandwidthLimiter::new(100); // 100 KB/s
        let cancel = AtomicBool::new(false);
        let pause = AtomicBool::new(false);
        let notify = Notify::new();

        let start = Instant::now();
        assert!(limiter.acquire(10 * 1024, &cancel, &pause, &notify).await); // ~100ms
        assert!(start.elapsed() >= Duration::from_millis(70));

        // Ensure pause notification aborts sleep immediately
        pause.store(true, Ordering::Relaxed);
        notify.notify_waiters();
        assert!(!limiter.acquire(50 * 1024, &cancel, &pause, &notify).await);
    }
}
