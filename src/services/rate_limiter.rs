use chrono::{DateTime, Duration, Utc};
use dashmap::DashMap;
use std::collections::VecDeque;
use std::sync::Arc;

const MAX_BUCKETS: usize = 50_000;

#[derive(Clone)]
pub struct IpRateLimiterService {
    buckets: Arc<DashMap<String, VecDeque<DateTime<Utc>>>>,
    sandbox_max_per_ip: usize,
    sandbox_window: Duration,
    register_max_per_ip: usize,
    register_window: Duration,
}

impl IpRateLimiterService {
    pub fn new(
        sandbox_max_per_ip: usize,
        sandbox_window_hours: i64,
        register_max_per_ip: usize,
        register_window_hours: i64,
    ) -> Self {
        Self {
            buckets: Arc::new(DashMap::new()),
            sandbox_max_per_ip,
            sandbox_window: Duration::hours(sandbox_window_hours.max(1)),
            register_max_per_ip,
            register_window: Duration::hours(register_window_hours.max(1)),
        }
    }

    pub fn try_acquire_quick_test(&self, ip: &str) -> bool {
        let norm = normalize_ip_key(ip);
        self.try_acquire(
            &format!("quick-test:{norm}"),
            self.sandbox_max_per_ip,
            self.sandbox_window,
            Utc::now(),
        )
    }

    pub fn try_acquire_register(&self, ip: &str) -> bool {
        let norm = normalize_ip_key(ip);
        self.try_acquire(
            &format!("register:{norm}"),
            self.register_max_per_ip,
            self.register_window,
            Utc::now(),
        )
    }

    pub fn try_acquire(
        &self,
        key: &str,
        max_attempts: usize,
        window: Duration,
        now: DateTime<Utc>,
    ) -> bool {
        if max_attempts == 0 {
            return true;
        }

        if !self.buckets.contains_key(key) && self.buckets.len() >= MAX_BUCKETS {
            self.evict_expired(now);
            if self.buckets.len() >= MAX_BUCKETS {
                let to_remove: Vec<String> = self
                    .buckets
                    .iter()
                    .take(1000)
                    .map(|e| e.key().clone())
                    .collect();
                for k in to_remove {
                    self.buckets.remove(&k);
                }
            }
        }

        let cutoff = now - window;
        let mut entry = self.buckets.entry(key.to_string()).or_default();
        while let Some(&front) = entry.front() {
            if front <= cutoff {
                entry.pop_front();
            } else {
                break;
            }
        }

        if entry.len() >= max_attempts {
            return false;
        }

        entry.push_back(now);
        true
    }

    pub fn evict_expired(&self, now: DateTime<Utc>) {
        let max_win = self.sandbox_window.max(self.register_window);
        let cutoff = now - max_win;
        self.buckets.retain(|_, q| {
            while let Some(&front) = q.front() {
                if front <= cutoff {
                    q.pop_front();
                } else {
                    break;
                }
            }
            !q.is_empty()
        });
    }
}

fn normalize_ip_key(ip: &str) -> String {
    let trimmed = ip.trim();
    if trimmed.is_empty() {
        "unknown".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_sliding_window_and_allows_after_expiry() {
        let limiter = IpRateLimiterService::new(2, 24, 5, 24);
        let t0 = Utc::now();
        let w = Duration::hours(24);
        assert!(limiter.try_acquire("quick-test:1.2.3.4", 2, w, t0));
        assert!(limiter.try_acquire("quick-test:1.2.3.4", 2, w, t0 + Duration::seconds(1)));
        assert!(!limiter.try_acquire("quick-test:1.2.3.4", 2, w, t0 + Duration::seconds(2)));
        assert!(limiter.try_acquire(
            "quick-test:1.2.3.4",
            2,
            w,
            t0 + Duration::hours(24) + Duration::seconds(1)
        ));
    }
}
