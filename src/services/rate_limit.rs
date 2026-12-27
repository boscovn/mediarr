use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use topcoat::context::Cx;
use topcoat::router::request::{client_ip, remote_addr};

const MAX_TRACKED_KEYS: usize = 4096;

/// Bounded in-memory sliding-window rate limiter for authentication endpoints.
#[derive(Debug)]
pub struct AuthRateLimiter {
    max_attempts: u32,
    window: Duration,
    buckets: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl AuthRateLimiter {
    pub fn new(max_attempts: u32, window: Duration) -> Self {
        Self {
            max_attempts,
            window,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.max_attempts > 0 && !self.window.is_zero()
    }

    /// Returns `Some(retry_after_seconds)` if any key has reached the rate limit.
    pub fn check(&self, keys: &[String]) -> Option<u64> {
        self.check_at(keys, Instant::now())
    }

    pub fn check_at(&self, keys: &[String], now: Instant) -> Option<u64> {
        if !self.is_enabled() || keys.is_empty() {
            return None;
        }
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let mut max_retry: Option<u64> = None;

        for key in keys {
            if let Some(entries) = map.get_mut(key) {
                prune_expired(entries, now, self.window);
                if entries.len() >= self.max_attempts as usize
                    && let Some(&oldest) = entries.front()
                {
                    let elapsed = now.saturating_duration_since(oldest);
                    let remaining = self.window.saturating_sub(elapsed).as_secs().max(1);
                    max_retry = Some(max_retry.map_or(remaining, |cur| cur.max(remaining)));
                }
            }
        }

        max_retry
    }

    pub fn record_attempt(&self, keys: &[String]) {
        self.record_attempt_at(keys, Instant::now());
    }

    pub fn record_attempt_at(&self, keys: &[String], now: Instant) {
        if !self.is_enabled() || keys.is_empty() {
            return;
        }
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());

        if map.len() >= MAX_TRACKED_KEYS {
            map.retain(|_, entries| {
                prune_expired(entries, now, self.window);
                !entries.is_empty()
            });
            if map.len() >= MAX_TRACKED_KEYS {
                map.clear();
            }
        }

        for key in keys {
            let entries = map.entry(key.clone()).or_default();
            prune_expired(entries, now, self.window);
            entries.push_back(now);
        }
    }

    pub fn clear(&self, key: &str) {
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(key);
    }
}

fn prune_expired(entries: &mut VecDeque<Instant>, now: Instant, window: Duration) {
    while let Some(&front) = entries.front() {
        if now.saturating_duration_since(front) >= window {
            entries.pop_front();
        } else {
            break;
        }
    }
}

/// Resolves the best client IP label for rate-limiting (honoring `TrustedProxies`).
pub fn client_ip_key(cx: &Cx) -> String {
    if let Some(ip) = client_ip(cx) {
        return ip.to_string();
    }
    if let Some(addr) = remote_addr(cx) {
        return addr.ip().to_string();
    }
    "unknown".to_string()
}

pub fn login_rate_limit_keys(cx: &Cx, identifier: &str) -> (Vec<String>, Option<String>) {
    let ip_key = format!("login-ip:{}", client_ip_key(cx));
    let trimmed = identifier.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        (vec![ip_key], None)
    } else {
        let acct_key = format!("login-acct:{trimmed}");
        (vec![ip_key, acct_key.clone()], Some(acct_key))
    }
}

pub fn register_rate_limit_keys(cx: &Cx) -> Vec<String> {
    vec![format!("register-ip:{}", client_ip_key(cx))]
}
