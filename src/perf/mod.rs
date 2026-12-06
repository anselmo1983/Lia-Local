//! LIA Local AI — F10.3 Performance Governance
//!
//! Enforces strict execution-path separation (`FAST_PATH`, `COGNITIVE_PATH`,
//! `FEDERATED_PATH`, `BACKGROUND_PATH`), circuit breaking, bounded concurrency
//! with backpressure, TTL caching with invalidation, and automatic background
//! task suspension during active local inference or GPU Studio reservations.

use crate::resources::ResourceState;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Performance budget targets defined by F10.3 Performance Governance.
pub const MAX_TPS_LOSS_PCT: f64 = 3.0;
pub const MAX_WARM_TTFT_OVERHEAD_MS: f64 = 100.0;
pub const MAX_IDLE_CLIENT_RAM_OVERHEAD_PCT: f64 = 10.0;
pub const MAX_CONCURRENT_COGNITIVE: usize = 4;
pub const MAX_CONCURRENT_FEDERATED: usize = 4;
pub const MAX_CONCURRENT_BACKGROUND: usize = 2;
pub const CIRCUIT_BREAKER_FAILURE_THRESHOLD: u32 = 3;
pub const CIRCUIT_BREAKER_COOLDOWN_SECS: u64 = 30;
pub const CACHE_TTL_FEDERATION_STATUS_SECS: u64 = 15;
pub const CACHE_TTL_CAPABILITIES_DISCOVER_SECS: u64 = 30;
pub const CACHE_TTL_RESOURCES_STATUS_SECS: u64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExecutionPath {
    FastPath,
    CognitivePath,
    FederatedPath,
    BackgroundPath,
}

impl ExecutionPath {
    pub fn as_header_value(&self) -> &'static str {
        match self {
            ExecutionPath::FastPath => "FAST_PATH",
            ExecutionPath::CognitivePath => "COGNITIVE_PATH",
            ExecutionPath::FederatedPath => "FEDERATED_PATH",
            ExecutionPath::BackgroundPath => "BACKGROUND_PATH",
        }
    }

    /// Classify an HTTP route into its canonical execution path.
    pub fn classify_route(path: &str) -> Self {
        if path == "/v1/chat/completions"
            || path == "/v1/models"
            || path == "/v1/roles"
            || path == "/v1/rags"
            || path == "/v1/embeddings"
            || path == "/v1/rerank"
            || path == "/"
            || path == "/playground"
            || path == "/playground.html"
            || path == "/arena"
            || path == "/arena.html"
            || path.starts_with("/v1/performance/")
        {
            ExecutionPath::FastPath
        } else if path == "/v1/rags/search" || path == "/v1/federation/context" {
            ExecutionPath::CognitivePath
        } else if path.starts_with("/v1/capabilities/")
            || path == "/v1/knowledge/query"
            || path == "/v1/knowledge/curation"
            || path == "/v1/federation/status"
            || path.starts_with("/v1/resources/")
        {
            ExecutionPath::FederatedPath
        } else {
            // /v1/sessions*, /v1/federation/{memorize,revoke,sync}, /v1/knowledge/{curate,cleanup/dry-run}
            ExecutionPath::BackgroundPath
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CircuitState {
    Closed,
    Open,
    HalfOpen,
}

#[derive(Debug)]
struct CircuitBreakerInner {
    state: CircuitState,
    consecutive_failures: u32,
    opened_at: Option<Instant>,
    cooldown: Duration,
    failure_threshold: u32,
}

impl CircuitBreakerInner {
    fn new(failure_threshold: u32, cooldown: Duration) -> Self {
        Self {
            state: CircuitState::Closed,
            consecutive_failures: 0,
            opened_at: None,
            cooldown,
            failure_threshold,
        }
    }

    fn allow_request(&mut self) -> bool {
        match self.state {
            CircuitState::Closed | CircuitState::HalfOpen => true,
            CircuitState::Open => {
                if let Some(opened_at) = self.opened_at {
                    if opened_at.elapsed() >= self.cooldown {
                        self.state = CircuitState::HalfOpen;
                        return true;
                    }
                }
                false
            }
        }
    }

    fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.opened_at = None;
        self.state = CircuitState::Closed;
    }

    fn record_failure(&mut self) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.consecutive_failures >= self.failure_threshold {
            self.state = CircuitState::Open;
            self.opened_at = Some(Instant::now());
        }
    }

    fn current_state(&mut self) -> CircuitState {
        if self.state == CircuitState::Open {
            if let Some(opened_at) = self.opened_at {
                if opened_at.elapsed() >= self.cooldown {
                    self.state = CircuitState::HalfOpen;
                }
            }
        }
        self.state
    }
}

struct CacheEntry {
    value: Value,
    expires_at: Instant,
}

/// RAII guard that tracks active `FAST_PATH` inference requests so background
/// tasks can yield automatically without contention.
pub struct FastPathGuard {
    inflight: Arc<AtomicUsize>,
}

impl Drop for FastPathGuard {
    fn drop(&mut self) {
        self.inflight.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Clone)]
pub struct PerformanceGovernor {
    fast_path_requests: Arc<AtomicU64>,
    cognitive_path_requests: Arc<AtomicU64>,
    federated_path_requests: Arc<AtomicU64>,
    background_path_requests: Arc<AtomicU64>,
    fast_path_inflight: Arc<AtomicUsize>,
    backpressure_rejections: Arc<AtomicU64>,
    cache_hits: Arc<AtomicU64>,
    cache_misses: Arc<AtomicU64>,
    circuit_short_circuits: Arc<AtomicU64>,
    background_suspensions: Arc<AtomicU64>,
    cognitive_sem: Arc<Semaphore>,
    federated_sem: Arc<Semaphore>,
    background_sem: Arc<Semaphore>,
    federation_cb: Arc<Mutex<CircuitBreakerInner>>,
    cache: Arc<Mutex<HashMap<String, CacheEntry>>>,
}

impl Default for PerformanceGovernor {
    fn default() -> Self {
        Self::new()
    }
}

impl PerformanceGovernor {
    pub fn new() -> Self {
        Self::with_limits(
            MAX_CONCURRENT_COGNITIVE,
            MAX_CONCURRENT_FEDERATED,
            MAX_CONCURRENT_BACKGROUND,
            CIRCUIT_BREAKER_FAILURE_THRESHOLD,
            Duration::from_secs(CIRCUIT_BREAKER_COOLDOWN_SECS),
        )
    }

    pub fn with_limits(
        max_cognitive: usize,
        max_federated: usize,
        max_background: usize,
        cb_threshold: u32,
        cb_cooldown: Duration,
    ) -> Self {
        Self {
            fast_path_requests: Arc::new(AtomicU64::new(0)),
            cognitive_path_requests: Arc::new(AtomicU64::new(0)),
            federated_path_requests: Arc::new(AtomicU64::new(0)),
            background_path_requests: Arc::new(AtomicU64::new(0)),
            fast_path_inflight: Arc::new(AtomicUsize::new(0)),
            backpressure_rejections: Arc::new(AtomicU64::new(0)),
            cache_hits: Arc::new(AtomicU64::new(0)),
            cache_misses: Arc::new(AtomicU64::new(0)),
            circuit_short_circuits: Arc::new(AtomicU64::new(0)),
            background_suspensions: Arc::new(AtomicU64::new(0)),
            cognitive_sem: Arc::new(Semaphore::new(max_cognitive)),
            federated_sem: Arc::new(Semaphore::new(max_federated)),
            background_sem: Arc::new(Semaphore::new(max_background)),
            federation_cb: Arc::new(Mutex::new(CircuitBreakerInner::new(
                cb_threshold,
                cb_cooldown,
            ))),
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Record a request entering the specified execution path.
    pub fn record_path(&self, path: ExecutionPath) {
        match path {
            ExecutionPath::FastPath => {
                self.fast_path_requests.fetch_add(1, Ordering::Relaxed);
            }
            ExecutionPath::CognitivePath => {
                self.cognitive_path_requests.fetch_add(1, Ordering::Relaxed);
            }
            ExecutionPath::FederatedPath => {
                self.federated_path_requests.fetch_add(1, Ordering::Relaxed);
            }
            ExecutionPath::BackgroundPath => {
                self.background_path_requests
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Mark an active `FAST_PATH` inference request (zero locks, pure atomic).
    pub fn enter_fast_path_inference(&self) -> FastPathGuard {
        self.fast_path_inflight.fetch_add(1, Ordering::SeqCst);
        FastPathGuard {
            inflight: self.fast_path_inflight.clone(),
        }
    }

    /// Acquire a bounded concurrency permit for non-fast-path workloads.
    /// Returns `None` under saturation (backpressure) so local inference is never starved.
    pub fn try_acquire_permit(&self, path: ExecutionPath) -> Option<OwnedSemaphorePermit> {
        let sem = match path {
            ExecutionPath::FastPath => return None,
            ExecutionPath::CognitivePath => self.cognitive_sem.clone(),
            ExecutionPath::FederatedPath => self.federated_sem.clone(),
            ExecutionPath::BackgroundPath => self.background_sem.clone(),
        };
        match sem.try_acquire_owned() {
            Ok(permit) => Some(permit),
            Err(_) => {
                self.backpressure_rejections.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    /// Determine whether background tasks (sync, curation, indexing) must be
    /// suspended to protect active local inference or GPU Studio rendering.
    pub fn should_suspend_background(&self, resource_state: ResourceState) -> Option<&'static str> {
        if matches!(
            resource_state,
            ResourceState::StudioReserved | ResourceState::Unloading | ResourceState::Draining
        ) {
            self.background_suspensions.fetch_add(1, Ordering::Relaxed);
            return Some("RESOURCE_CONTROLLER_RESERVED");
        }
        if self.fast_path_inflight.load(Ordering::SeqCst) > 0 {
            self.background_suspensions.fetch_add(1, Ordering::Relaxed);
            return Some("FAST_PATH_ACTIVE_INFERENCE");
        }
        None
    }

    /// Circuit breaker check before calling CT112/PVE.
    pub fn allow_federated_call(&self) -> bool {
        let allowed = self.federation_cb.lock().allow_request();
        if !allowed {
            self.circuit_short_circuits.fetch_add(1, Ordering::Relaxed);
        }
        allowed
    }

    pub fn record_federated_success(&self) {
        self.federation_cb.lock().record_success();
    }

    pub fn record_federated_failure(&self) {
        self.federation_cb.lock().record_failure();
    }

    /// Retrieve a cached read-only JSON payload if not expired.
    pub fn cache_get(&self, key: &str) -> Option<Value> {
        let mut map = self.cache.lock();
        if let Some(entry) = map.get(key) {
            if Instant::now() < entry.expires_at {
                self.cache_hits.fetch_add(1, Ordering::Relaxed);
                return Some(entry.value.clone());
            }
            map.remove(key);
        }
        self.cache_misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// Store a read-only JSON payload with bounded TTL.
    pub fn cache_set(&self, key: &str, value: Value, ttl: Duration) {
        let mut map = self.cache.lock();
        if map.len() >= 64 {
            let now = Instant::now();
            map.retain(|_, v| v.expires_at > now);
        }
        map.insert(
            key.to_string(),
            CacheEntry {
                value,
                expires_at: Instant::now() + ttl,
            },
        );
    }

    pub fn cache_invalidate(&self, key: &str) {
        self.cache.lock().remove(key);
    }

    pub fn cache_invalidate_all(&self) -> usize {
        let mut map = self.cache.lock();
        let n = map.len();
        map.clear();
        n
    }

    /// Pure in-memory status snapshot. Never wakes models, never hits PVE, never spawns subprocesses.
    pub fn status_snapshot(&self, resource_state: ResourceState) -> Value {
        let cb_state = self.federation_cb.lock().current_state();
        let cache_entries = self.cache.lock().len();
        let fast_inflight = self.fast_path_inflight.load(Ordering::SeqCst);
        let bg_suspended = matches!(
            resource_state,
            ResourceState::StudioReserved | ResourceState::Unloading | ResourceState::Draining
        ) || fast_inflight > 0;

        json!({
            "governance": "F10.3",
            "fast_path_independent_of_pve": true,
            "telemetry_wakes_models": false,
            "execution_paths": {
                "FAST_PATH": self.fast_path_requests.load(Ordering::Relaxed),
                "COGNITIVE_PATH": self.cognitive_path_requests.load(Ordering::Relaxed),
                "FEDERATED_PATH": self.federated_path_requests.load(Ordering::Relaxed),
                "BACKGROUND_PATH": self.background_path_requests.load(Ordering::Relaxed),
            },
            "concurrency": {
                "fast_path_inflight": fast_inflight,
                "cognitive_available": self.cognitive_sem.available_permits(),
                "federated_available": self.federated_sem.available_permits(),
                "background_available": self.background_sem.available_permits(),
                "backpressure_rejections": self.backpressure_rejections.load(Ordering::Relaxed),
            },
            "circuit_breaker": {
                "federation_state": cb_state,
                "failure_threshold": CIRCUIT_BREAKER_FAILURE_THRESHOLD,
                "cooldown_secs": CIRCUIT_BREAKER_COOLDOWN_SECS,
                "short_circuits": self.circuit_short_circuits.load(Ordering::Relaxed),
            },
            "cache": {
                "entries": cache_entries,
                "hits": self.cache_hits.load(Ordering::Relaxed),
                "misses": self.cache_misses.load(Ordering::Relaxed),
            },
            "background_control": {
                "suspended": bg_suspended,
                "resource_state": resource_state,
                "suspensions_total": self.background_suspensions.load(Ordering::Relaxed),
            },
            "budgets": {
                "max_tps_loss_pct": MAX_TPS_LOSS_PCT,
                "max_warm_ttft_overhead_ms": MAX_WARM_TTFT_OVERHEAD_MS,
                "max_idle_client_ram_overhead_pct": MAX_IDLE_CLIENT_RAM_OVERHEAD_PCT,
                "mandatory_federated_calls_fast_path": 0,
                "mandatory_new_runtimes": 0,
                "mandatory_new_models": 0,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_execution_path_classification() {
        assert_eq!(
            ExecutionPath::classify_route("/v1/chat/completions"),
            ExecutionPath::FastPath
        );
        assert_eq!(
            ExecutionPath::classify_route("/v1/models"),
            ExecutionPath::FastPath
        );
        assert_eq!(
            ExecutionPath::classify_route("/v1/federation/context"),
            ExecutionPath::CognitivePath
        );
        assert_eq!(
            ExecutionPath::classify_route("/v1/capabilities/discover"),
            ExecutionPath::FederatedPath
        );
        assert_eq!(
            ExecutionPath::classify_route("/v1/knowledge/query"),
            ExecutionPath::FederatedPath
        );
        assert_eq!(
            ExecutionPath::classify_route("/v1/federation/sync"),
            ExecutionPath::BackgroundPath
        );
    }

    #[test]
    fn test_circuit_breaker_opens_and_recovers() {
        let gov = PerformanceGovernor::with_limits(2, 2, 1, 2, Duration::from_millis(10));
        assert!(gov.allow_federated_call());
        gov.record_federated_failure();
        assert!(gov.allow_federated_call());
        gov.record_federated_failure();
        // Now open
        assert!(!gov.allow_federated_call());
        std::thread::sleep(Duration::from_millis(15));
        // Cooldown elapsed -> HalfOpen allows probe
        assert!(gov.allow_federated_call());
        gov.record_federated_success();
        assert!(gov.allow_federated_call());
    }

    #[test]
    fn test_ttl_cache_hit_and_invalidation() {
        let gov = PerformanceGovernor::new();
        assert!(gov.cache_get("fed_status").is_none());
        gov.cache_set("fed_status", json!({"online": true}), Duration::from_secs(10));
        assert_eq!(gov.cache_get("fed_status"), Some(json!({"online": true})));
        gov.cache_invalidate("fed_status");
        assert!(gov.cache_get("fed_status").is_none());
    }

    #[test]
    fn test_backpressure_bounded_concurrency() {
        let gov = PerformanceGovernor::with_limits(1, 1, 1, 3, Duration::from_secs(30));
        let p1 = gov.try_acquire_permit(ExecutionPath::FederatedPath);
        assert!(p1.is_some());
        let p2 = gov.try_acquire_permit(ExecutionPath::FederatedPath);
        assert!(p2.is_none());
        drop(p1);
        let p3 = gov.try_acquire_permit(ExecutionPath::FederatedPath);
        assert!(p3.is_some());
    }

    #[test]
    fn test_background_suspension_under_fast_path_and_studio_reserve() {
        let gov = PerformanceGovernor::new();
        assert!(gov
            .should_suspend_background(ResourceState::Available)
            .is_none());
        assert_eq!(
            gov.should_suspend_background(ResourceState::StudioReserved),
            Some("RESOURCE_CONTROLLER_RESERVED")
        );
        let _guard = gov.enter_fast_path_inference();
        assert_eq!(
            gov.should_suspend_background(ResourceState::Available),
            Some("FAST_PATH_ACTIVE_INFERENCE")
        );
        drop(_guard);
        assert!(gov
            .should_suspend_background(ResourceState::Available)
            .is_none());
    }
}
