use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

pub const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";
pub const DEFAULT_POLYSTRATA_URL: &str = "http://127.0.0.1:18090";
pub const DEFAULT_LLAMA_URL: &str = "http://127.0.0.1:18085";
pub const DEFAULT_GATEWAY_URL: &str = "http://192.168.18.250:11440";

const TELEMETRY_PROBE_TIMEOUT_MS: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ResourceState {
    Available,
    InferenceActive,
    Draining,
    Unloading,
    Released,
    StudioReserved,
    PartialRelease,
    Error,
}

impl fmt::Display for ResourceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Available => "AVAILABLE",
            Self::InferenceActive => "INFERENCE_ACTIVE",
            Self::Draining => "DRAINING",
            Self::Unloading => "UNLOADING",
            Self::Released => "RELEASED",
            Self::StudioReserved => "STUDIO_RESERVED",
            Self::PartialRelease => "PARTIAL_RELEASE",
            Self::Error => "ERROR",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReservationInfo {
    pub owner: String,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_id: Option<String>,
    pub reserved_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeActionResult {
    pub runtime: String,
    pub status: String,
    pub models_unloaded: Vec<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResidentModelInfo {
    pub runtime: String,
    pub model: String,
    pub size_mib: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub gpu_name: Option<String>,
    pub vram_total_mib: Option<u64>,
    pub vram_used_mib: Option<u64>,
    pub vram_free_mib: Option<u64>,
    pub gpu_util_pct: Option<u64>,
    pub ram_total_mib: u64,
    pub ram_available_mib: u64,
    pub inference_pss_mib: u64,
    pub resident_models: Vec<ResidentModelInfo>,
    pub measured_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceEvent {
    pub timestamp: String,
    pub event: String,
    pub state: ResourceState,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedResourceState {
    state: ResourceState,
    reservation: Option<ReservationInfo>,
    idle_unload_seconds: Option<u64>,
    last_reclaimed_vram_mib: i64,
    last_reclaimed_ram_mib: i64,
    last_results: Vec<RuntimeActionResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceStatusSnapshot {
    pub state: ResourceState,
    pub active_requests: usize,
    pub reservation: Option<ReservationInfo>,
    pub idle_unload_seconds: Option<u64>,
    pub last_reclaimed_vram_mib: i64,
    pub last_reclaimed_ram_mib: i64,
    pub last_results: Vec<RuntimeActionResult>,
    pub telemetry: TelemetrySnapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconciliation_warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authority: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fabric_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RuntimeEndpoints {
    pub ollama_url: String,
    pub polystrata_url: String,
    pub llama_url: String,
    pub gateway_url: Option<String>,
    pub gateway_api_key: Option<String>,
}

impl Default for RuntimeEndpoints {
    fn default() -> Self {
        let gateway_api_key = std::env::var("LIA_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let gateway_url = std::env::var("LIA_GATEWAY_URL")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                if gateway_api_key.is_some() {
                    Some(DEFAULT_GATEWAY_URL.to_string())
                } else {
                    None
                }
            });
        Self {
            ollama_url: std::env::var("LIA_OLLAMA_URL")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_string()),
            polystrata_url: std::env::var("LIA_POLYSTRATA_URL")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_POLYSTRATA_URL.to_string()),
            llama_url: std::env::var("LIA_LLAMA_URL")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_LLAMA_URL.to_string()),
            gateway_url,
            gateway_api_key,
        }
    }
}

struct InnerState {
    state: ResourceState,
    active_requests: usize,
    reservation: Option<ReservationInfo>,
    idle_unload_seconds: Option<u64>,
    last_reclaimed_vram_mib: i64,
    last_reclaimed_ram_mib: i64,
    last_results: Vec<RuntimeActionResult>,
    last_operation_outcome: Option<String>,
    last_operation_reason: Option<String>,
    events: Vec<ResourceEvent>,
    last_activity: Instant,
    last_state_mtime: Option<SystemTime>,
}

#[derive(Clone)]
pub struct ResourceController {
    state_file: PathBuf,
    endpoints: RuntimeEndpoints,
    http: Arc<OnceLock<Client>>,
    inner: Arc<Mutex<InnerState>>,
}

pub struct AdmissionGuard {
    inner: Arc<Mutex<InnerState>>,
}

impl Drop for AdmissionGuard {
    fn drop(&mut self) {
        let mut guard = self.inner.lock();
        guard.active_requests = guard.active_requests.saturating_sub(1);
        guard.last_activity = Instant::now();
        if guard.active_requests == 0 && guard.state == ResourceState::InferenceActive {
            guard.state = ResourceState::Available;
        }
    }
}

impl ResourceController {
    pub fn new(config_dir: &Path) -> Self {
        Self::with_endpoints(config_dir, RuntimeEndpoints::default())
    }

    pub fn with_endpoints(config_dir: &Path, endpoints: RuntimeEndpoints) -> Self {
        let state_file = config_dir.join("resource_state.json");

        let (state, reservation, idle_unload_seconds, reclaimed_vram, reclaimed_ram, last_results) =
            load_persisted_state_fail_closed(&state_file);
        let last_state_mtime = fs::metadata(&state_file).and_then(|m| m.modified()).ok();

        let initial_event = ResourceEvent {
            timestamp: chrono::Utc::now().to_rfc3339(),
            event: "controller_init".into(),
            state,
            detail: "Resource controller initialized".into(),
        };

        Self {
            state_file,
            endpoints,
            http: Arc::new(OnceLock::new()),
            inner: Arc::new(Mutex::new(InnerState {
                state,
                active_requests: 0,
                reservation,
                idle_unload_seconds,
                last_reclaimed_vram_mib: reclaimed_vram,
                last_reclaimed_ram_mib: reclaimed_ram,
                last_results,
                last_operation_outcome: None,
                last_operation_reason: None,
                events: vec![initial_event],
                last_activity: Instant::now(),
                last_state_mtime,
            })),
        }
    }

    fn http(&self) -> &Client {
        self.http.get_or_init(|| {
            Client::builder()
                .timeout(Duration::from_secs(6))
                .no_proxy()
                .build()
                .unwrap_or_else(|_| Client::new())
        })
    }

    pub fn try_admit_inference(
        &self,
    ) -> std::result::Result<AdmissionGuard, (ResourceState, String)> {
        let mut guard = self.inner.lock();
        match guard.state {
            ResourceState::Available
            | ResourceState::InferenceActive
            | ResourceState::Released
            | ResourceState::PartialRelease => {
                guard.active_requests = guard.active_requests.saturating_add(1);
                guard.state = ResourceState::InferenceActive;
                guard.last_activity = Instant::now();
                Ok(AdmissionGuard {
                    inner: self.inner.clone(),
                })
            }
            ResourceState::StudioReserved => {
                let owner = guard
                    .reservation
                    .as_ref()
                    .map(|r| r.owner.as_str())
                    .unwrap_or("lia-studio");
                Err((
                    ResourceState::StudioReserved,
                    format!(
                        "GPU_STUDIO_RESERVED: GPU is reserved by '{owner}'; local inference and model autoload are blocked until resume"
                    ),
                ))
            }
            ResourceState::Draining | ResourceState::Unloading => Err((
                guard.state,
                format!(
                    "GPU_TRANSITIONING: Resource controller is currently {}; retry after operation completes",
                    guard.state
                ),
            )),
            ResourceState::Error => Err((
                ResourceState::Error,
                "GPU_CONTROLLER_FAIL_CLOSED: Resource state is inconsistent; run /v1/resources/resume to recover".into(),
            )),
        }
    }

    pub fn set_idle_unload_seconds(&self, seconds: Option<u64>) -> Result<()> {
        let mut guard = self.inner.lock();
        guard.idle_unload_seconds = seconds;
        guard.last_activity = Instant::now();
        push_event(
            &mut guard,
            "policy_updated",
            format!("idle_unload_seconds={seconds:?}"),
        );
        self.persist_locked(&mut guard)
    }

    #[allow(dead_code)]
    pub fn is_idle_unload_due(&self) -> bool {
        let guard = self.inner.lock();
        let Some(threshold_secs) = guard.idle_unload_seconds else {
            return false;
        };
        if threshold_secs == 0
            || guard.active_requests > 0
            || guard.state != ResourceState::Available
        {
            return false;
        }
        guard.last_activity.elapsed() >= Duration::from_secs(threshold_secs)
    }

    pub fn reload_state_if_disk_newer(&self) {
        let Ok(meta) = fs::metadata(&self.state_file) else {
            return;
        };
        let Ok(disk_mtime) = meta.modified() else {
            return;
        };
        let mut guard = self.inner.lock();
        if guard.active_requests > 0
            || matches!(
                guard.state,
                ResourceState::Draining | ResourceState::Unloading
            )
        {
            return;
        }
        let is_newer = match guard.last_state_mtime {
            Some(prev) => disk_mtime > prev,
            None => true,
        };
        if !is_newer {
            return;
        }
        let (state, reservation, idle_unload_seconds, reclaimed_vram, reclaimed_ram, last_results) =
            load_persisted_state_fail_closed(&self.state_file);
        guard.state = state;
        guard.reservation = reservation;
        guard.idle_unload_seconds = idle_unload_seconds;
        guard.last_reclaimed_vram_mib = reclaimed_vram;
        guard.last_reclaimed_ram_mib = reclaimed_ram;
        guard.last_results = last_results;
        guard.last_state_mtime = Some(disk_mtime);
        push_event(
            &mut guard,
            "state_reloaded_from_disk",
            format!("Reloaded newer persisted state ({state})"),
        );
    }

    fn persist_locked(&self, guard: &mut InnerState) -> Result<()> {
        persist_state_atomic(&self.state_file, guard)?;
        guard.last_state_mtime = fs::metadata(&self.state_file)
            .and_then(|m| m.modified())
            .ok();
        Ok(())
    }

    pub fn current_state(&self) -> ResourceState {
        self.inner.lock().state
    }

    pub fn recent_events(&self) -> Vec<ResourceEvent> {
        self.inner.lock().events.clone()
    }

    fn fabric_request(
        &self,
        method: reqwest::Method,
        path: &str,
    ) -> Option<reqwest::RequestBuilder> {
        let base = self.endpoints.gateway_url.as_deref()?.trim_end_matches('/');
        let url = format!("{base}{path}");
        let mut req = self.http().request(method, &url);
        if let Some(key) = self.endpoints.gateway_api_key.as_deref() {
            req = req.bearer_auth(key);
        }
        Some(req)
    }

    async fn fabric_status_snapshot(&self) -> Option<ResourceStatusSnapshot> {
        let req = self.fabric_request(reqwest::Method::GET, "/v1/resources")?;
        let resp = match req.timeout(Duration::from_secs(3)).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                let mut guard = self.inner.lock();
                guard.last_operation_outcome = Some("GATEWAY_ERROR".into());
                guard.last_operation_reason = Some(format!(
                    "Fabric GET /v1/resources returned HTTP {}",
                    r.status()
                ));
                return None;
            }
            Err(err) => {
                let mut guard = self.inner.lock();
                guard.last_operation_outcome = Some("GATEWAY_UNAVAILABLE".into());
                guard.last_operation_reason = Some(format!("Fabric gateway unreachable: {err}"));
                return None;
            }
        };
        let doc: Value = resp.json().await.ok()?;
        let fabric_state = doc["gateway"]["state"]
            .as_str()
            .unwrap_or("UNKNOWN")
            .to_string();
        let active_req = doc["gateway"]["active_request"].as_bool().unwrap_or(false);
        let res_active = doc["reservation"]["active"].as_bool().unwrap_or(false);
        let mapped_state = if res_active {
            ResourceState::StudioReserved
        } else if fabric_state == "HOLD" {
            ResourceState::Error
        } else if active_req {
            ResourceState::InferenceActive
        } else {
            ResourceState::Available
        };

        let mut resident_models = Vec::new();
        if let Some(runtimes) = doc["runtimes"].as_object() {
            for (rt_name, rt_val) in runtimes {
                if rt_val["residency"].as_str() == Some("RESIDENT") {
                    let model = rt_val["model"].as_str().unwrap_or("active").to_string();
                    let size_mib = rt_val["vram_mib"].as_u64();
                    resident_models.push(ResidentModelInfo {
                        runtime: rt_name.clone(),
                        model,
                        size_mib,
                    });
                }
            }
        }

        let phys = &doc["physical"];
        let gpu_name = read_gpu_name_quick();
        let telemetry = TelemetrySnapshot {
            gpu_name,
            vram_total_mib: phys["vram_total_mib"].as_u64(),
            vram_used_mib: phys["vram_used_mib"].as_u64(),
            vram_free_mib: phys["vram_free_mib"].as_u64(),
            gpu_util_pct: phys["gpu_util_pct"].as_u64(),
            ram_total_mib: phys["ram_total_mib"].as_u64().unwrap_or(0),
            ram_available_mib: phys["ram_available_mib"].as_u64().unwrap_or(0),
            inference_pss_mib: doc["managed"]["ram_mib"].as_u64().unwrap_or(0),
            resident_models,
            measured_at: doc["sampled_at"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
        };

        let mut guard = self.inner.lock();
        if res_active {
            let owner = doc["reservation"]["owner"]
                .as_str()
                .unwrap_or("lia-studio")
                .to_string();
            let reason = doc["reservation"]["reason"]
                .as_str()
                .unwrap_or("studio_mode")
                .to_string();
            let job_id = doc["reservation"]["job_id"].as_str().map(|s| s.to_string());
            let reserved_at = doc["reservation"]["reserved_at"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
            let existing_lease = guard.reservation.as_ref().and_then(|r| r.lease_id.clone());
            guard.reservation = Some(ReservationInfo {
                owner,
                reason,
                job_id,
                lease_id: existing_lease,
                reserved_at,
            });
        } else {
            guard.reservation = None;
        }
        guard.state = mapped_state;
        if guard.last_operation_outcome.as_deref() == Some("GATEWAY_UNAVAILABLE") {
            guard.last_operation_outcome = None;
            guard.last_operation_reason = None;
        }
        let authority = doc["authority"]
            .as_str()
            .unwrap_or("lia-local-fabric")
            .to_string();
        let active_requests = if active_req {
            guard.active_requests.max(1)
        } else {
            guard.active_requests
        };
        Some(ResourceStatusSnapshot {
            state: guard.state,
            active_requests,
            reservation: guard.reservation.clone(),
            idle_unload_seconds: doc["gateway"]["idle_seconds"]
                .as_u64()
                .or(guard.idle_unload_seconds),
            last_reclaimed_vram_mib: guard.last_reclaimed_vram_mib,
            last_reclaimed_ram_mib: guard.last_reclaimed_ram_mib,
            last_results: guard.last_results.clone(),
            telemetry,
            reconciliation_warning: doc["gateway"]["hold_reason"]
                .as_str()
                .map(|r| format!("FABRIC_HOLD: {r}")),
            authority: Some(authority),
            fabric_state: Some(fabric_state),
            operation_outcome: guard.last_operation_outcome.clone(),
            operation_reason: guard.last_operation_reason.clone(),
        })
    }

    pub async fn status(&self) -> ResourceStatusSnapshot {
        self.reload_state_if_disk_newer();
        if self.endpoints.gateway_url.is_some() {
            if let Some(snap) = self.fabric_status_snapshot().await {
                return snap;
            }
        }
        let telemetry = self.collect_telemetry().await;
        let active_gpu_pids = read_active_ai_gpu_pids();
        let guard = self.inner.lock();
        let reconciliation_warning = reconcile_physical_logical_state(
            guard.state,
            &telemetry.resident_models,
            &active_gpu_pids,
        );
        let authority = if self.endpoints.gateway_url.is_some() {
            Some("lia-local-fabric (unreachable)".into())
        } else {
            Some("lia-local-standalone".into())
        };
        ResourceStatusSnapshot {
            state: guard.state,
            active_requests: guard.active_requests,
            reservation: guard.reservation.clone(),
            idle_unload_seconds: guard.idle_unload_seconds,
            last_reclaimed_vram_mib: guard.last_reclaimed_vram_mib,
            last_reclaimed_ram_mib: guard.last_reclaimed_ram_mib,
            last_results: guard.last_results.clone(),
            telemetry,
            reconciliation_warning,
            authority,
            fabric_state: None,
            operation_outcome: guard.last_operation_outcome.clone(),
            operation_reason: guard.last_operation_reason.clone(),
        }
    }

    pub async fn release_resources(&self, drain_timeout_ms: u64) -> Result<ResourceStatusSnapshot> {
        if let Some(req) = self.fabric_request(reqwest::Method::POST, "/v1/resources/release") {
            let wait_seconds = (drain_timeout_ms.min(30_000) as f64) / 1000.0;
            let resp = req
                .timeout(Duration::from_secs(50))
                .json(&json!({ "wait_seconds": wait_seconds }))
                .send()
                .await
                .map_err(|err| {
                    let mut guard = self.inner.lock();
                    guard.last_operation_outcome = Some("GATEWAY_UNAVAILABLE".into());
                    guard.last_operation_reason =
                        Some(format!("Fabric gateway unreachable: {err}"));
                    anyhow!("GATEWAY_UNAVAILABLE: cannot reach lia-model-gateway Fabric ({err})")
                })?;
            let status_code = resp.status();
            let doc: Value = resp
                .json()
                .await
                .context("Invalid JSON from Fabric POST /v1/resources/release")?;
            let outcome = doc["outcome"].as_str().unwrap_or("UNKNOWN").to_string();
            let reason = doc["reason"]
                .as_str()
                .or_else(|| doc["note"].as_str())
                .unwrap_or("")
                .to_string();

            if !status_code.is_success() || outcome != "RESOURCE_RELEASE_VERIFIED" {
                let mut guard = self.inner.lock();
                guard.last_operation_outcome = Some(outcome.clone());
                guard.last_operation_reason = if reason.is_empty() {
                    None
                } else {
                    Some(reason.clone())
                };
                guard.last_results = vec![RuntimeActionResult {
                    runtime: "lia-local-fabric".into(),
                    status: outcome.to_lowercase(),
                    models_unloaded: vec![],
                    detail: format!("{outcome}: {reason}"),
                }];
                push_event(
                    &mut guard,
                    "fabric_release_refused",
                    format!(
                        "http={} outcome={outcome} reason={reason}",
                        status_code.as_u16()
                    ),
                );
                let _ = self.persist_locked(&mut guard);
                bail!("{outcome}: {reason}");
            }

            let released_obj = &doc["released"];
            let unloaded_runtime = released_obj["runtime"].as_str();
            let unloaded_model = released_obj["model"].as_str();
            let phys_before = doc["physical"]["before"]["vram_used_mib"].as_i64();
            let phys_after = doc["physical"]["after"]["vram_used_mib"].as_i64();
            let reclaimed_vram = released_obj["vram_mib"]
                .as_i64()
                .or_else(|| match (phys_before, phys_after) {
                    (Some(b), Some(a)) => Some((b - a).max(0)),
                    _ => None,
                })
                .unwrap_or(0)
                .max(0);
            let ram_before = doc["physical"]["before"]["ram_available_mib"].as_i64();
            let ram_after = doc["physical"]["after"]["ram_available_mib"].as_i64();
            let reclaimed_ram = released_obj["ram_mib"]
                .as_i64()
                .or_else(|| match (ram_before, ram_after) {
                    (Some(b), Some(a)) => Some((a - b).max(0)),
                    _ => None,
                })
                .unwrap_or(0)
                .max(0);

            let mut results = Vec::new();
            for rt in ["ollama", "polystrata", "llama.cpp"] {
                if unloaded_runtime == Some(rt) {
                    results.push(RuntimeActionResult {
                        runtime: rt.into(),
                        status: "unloaded".into(),
                        models_unloaded: unloaded_model.map(|m| vec![m.into()]).unwrap_or_default(),
                        detail: format!(
                            "RESOURCE_RELEASE_VERIFIED via Fabric (reclaimed {} MiB VRAM, {} MiB RAM)",
                            reclaimed_vram, reclaimed_ram
                        ),
                    });
                } else {
                    results.push(RuntimeActionResult {
                        runtime: rt.into(),
                        status: "already_idle".into(),
                        models_unloaded: vec![],
                        detail: "Idle under Fabric authority".into(),
                    });
                }
            }

            {
                let mut guard = self.inner.lock();
                guard.last_reclaimed_vram_mib = reclaimed_vram;
                guard.last_reclaimed_ram_mib = reclaimed_ram;
                guard.last_results = results;
                guard.last_operation_outcome = Some(outcome.clone());
                guard.last_operation_reason = if reason.is_empty() {
                    None
                } else {
                    Some(reason)
                };
                if guard.reservation.is_none() {
                    guard.state = ResourceState::Released;
                }
                push_event(
                    &mut guard,
                    "release_completed",
                    format!(
                        "authority=lia-local-fabric outcome={outcome} reclaimed_vram_mib={reclaimed_vram} reclaimed_ram_mib={reclaimed_ram}"
                    ),
                );
                let _ = self.persist_locked(&mut guard);
            }
            return Ok(self.status().await);
        }

        let before = self.collect_telemetry().await;

        {
            let mut guard = self.inner.lock();
            if guard.state == ResourceState::Unloading || guard.state == ResourceState::Draining {
                bail!("Resource release already in progress ({})", guard.state);
            }
            guard.state = ResourceState::Draining;
            push_event(
                &mut guard,
                "draining_started",
                "Waiting for active requests",
            );
        }

        let deadline = Instant::now() + Duration::from_millis(drain_timeout_ms.min(30_000));
        loop {
            let active = self.inner.lock().active_requests;
            if active == 0 {
                break;
            }
            if Instant::now() >= deadline {
                let mut guard = self.inner.lock();
                guard.state = ResourceState::InferenceActive;
                push_event(&mut guard, "drain_timeout", "Active requests still running");
                bail!("Drain timeout: {active} active inference request(s) still running");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        {
            let mut guard = self.inner.lock();
            guard.state = ResourceState::Unloading;
            push_event(
                &mut guard,
                "unloading_started",
                "Unloading managed runtimes",
            );
        }

        let (ollama_res, poly_res, llama_res) = tokio::join!(
            self.unload_ollama(),
            self.unload_polystrata(),
            self.unload_llama(),
        );
        let results = vec![ollama_res, poly_res, llama_res];
        let any_error = results.iter().any(|r| r.status == "error");
        let any_ok = results
            .iter()
            .any(|r| r.status == "unloaded" || r.status == "already_idle");

        let after = self.collect_telemetry().await;
        let reclaimed_vram = match (before.vram_used_mib, after.vram_used_mib) {
            (Some(b), Some(a)) => (b as i64) - (a as i64),
            _ => 0,
        };
        let reclaimed_ram = (after.ram_available_mib as i64) - (before.ram_available_mib as i64);

        let final_state = if !any_error {
            ResourceState::Released
        } else if any_ok {
            ResourceState::PartialRelease
        } else {
            ResourceState::Error
        };

        {
            let mut guard = self.inner.lock();
            if guard.reservation.is_some() && !any_error {
                guard.state = ResourceState::StudioReserved;
            } else {
                guard.state = final_state;
            }
            guard.last_reclaimed_vram_mib = reclaimed_vram.max(0);
            guard.last_reclaimed_ram_mib = reclaimed_ram.max(0);
            guard.last_results = results;
            let detail = format!(
                "state={} reclaimed_vram_mib={} reclaimed_ram_mib={}",
                guard.state, guard.last_reclaimed_vram_mib, guard.last_reclaimed_ram_mib
            );
            push_event(&mut guard, "release_completed", detail);
            let _ = self.persist_locked(&mut guard);
        }

        Ok(self.status().await)
    }

    pub async fn reserve_studio(
        &self,
        owner: &str,
        reason: &str,
        job_id: Option<String>,
        drain_timeout_ms: u64,
    ) -> Result<ResourceStatusSnapshot> {
        let reservation = ReservationInfo {
            owner: if owner.trim().is_empty() {
                "lia-studio".to_string()
            } else {
                owner.trim().to_string()
            },
            reason: if reason.trim().is_empty() {
                "studio_gpu_reservation".to_string()
            } else {
                reason.trim().to_string()
            },
            job_id: job_id.filter(|v| !v.trim().is_empty()),
            lease_id: None,
            reserved_at: chrono::Utc::now().to_rfc3339(),
        };

        if let Some(req) = self.fabric_request(reqwest::Method::POST, "/v1/resources/reserve") {
            let mut body = json!({
                "owner": reservation.owner,
                "reason": reservation.reason,
                "drain_timeout_ms": drain_timeout_ms.min(30_000),
            });
            if let Some(ref jid) = reservation.job_id {
                body["job_id"] = json!(jid);
            }
            let resp = req
                .timeout(Duration::from_secs(50))
                .json(&body)
                .send()
                .await
                .map_err(|err| {
                    let mut guard = self.inner.lock();
                    guard.last_operation_outcome = Some("GATEWAY_UNAVAILABLE".into());
                    guard.last_operation_reason =
                        Some(format!("Fabric gateway unreachable: {err}"));
                    anyhow!("GATEWAY_UNAVAILABLE: cannot reach lia-model-gateway Fabric ({err})")
                })?;
            let status_code = resp.status();
            let doc: Value = resp
                .json()
                .await
                .context("Invalid JSON from Fabric POST /v1/resources/reserve")?;
            let outcome = doc["outcome"].as_str().unwrap_or("UNKNOWN").to_string();
            let reason_str = doc["reason"].as_str().unwrap_or("").to_string();
            if !status_code.is_success() || outcome != "STUDIO_RESERVED" {
                let mut guard = self.inner.lock();
                guard.last_operation_outcome = Some(outcome.clone());
                guard.last_operation_reason = if reason_str.is_empty() {
                    None
                } else {
                    Some(reason_str.clone())
                };
                push_event(
                    &mut guard,
                    "studio_reserve_refused",
                    format!(
                        "http={} outcome={outcome} reason={reason_str}",
                        status_code.as_u16()
                    ),
                );
                let _ = self.persist_locked(&mut guard);
                bail!("{outcome}: {reason_str}");
            }
            let lease_id = doc["lease_id"].as_str().map(|s| s.to_string());
            let mut saved_res = reservation;
            saved_res.lease_id = lease_id;
            let reclaimed_vram = doc["released"]["vram_mib"].as_i64().unwrap_or(0).max(0);
            let reclaimed_ram = doc["released"]["ram_mib"].as_i64().unwrap_or(0).max(0);
            {
                let mut guard = self.inner.lock();
                guard.reservation = Some(saved_res);
                guard.state = ResourceState::StudioReserved;
                guard.last_reclaimed_vram_mib = reclaimed_vram;
                guard.last_reclaimed_ram_mib = reclaimed_ram;
                guard.last_operation_outcome = Some(outcome);
                guard.last_operation_reason = None;
                push_event(
                    &mut guard,
                    "studio_reserved",
                    format!(
                        "GPU globally reserved via Fabric (reclaimed_vram_mib={reclaimed_vram})"
                    ),
                );
                let _ = self.persist_locked(&mut guard);
            }
            return Ok(self.status().await);
        }

        {
            let mut guard = self.inner.lock();
            guard.reservation = Some(reservation.clone());
            push_event(
                &mut guard,
                "studio_reserve_requested",
                format!("owner={} reason={}", reservation.owner, reservation.reason),
            );
            self.persist_locked(&mut guard)?;
        }

        let snap = self.release_resources(drain_timeout_ms).await?;
        {
            let mut guard = self.inner.lock();
            if guard.state == ResourceState::Released {
                guard.state = ResourceState::StudioReserved;
                push_event(
                    &mut guard,
                    "studio_reserved",
                    "GPU reserved for Studio Mode",
                );
                let _ = self.persist_locked(&mut guard);
            }
        }
        Ok(ResourceStatusSnapshot {
            state: self.inner.lock().state,
            ..snap
        })
    }

    pub async fn resume_ai(&self) -> Result<ResourceStatusSnapshot> {
        if let Some(req) = self.fabric_request(reqwest::Method::POST, "/v1/resources/resume") {
            let (owner, lease_id) = {
                let guard = self.inner.lock();
                (
                    guard.reservation.as_ref().map(|r| r.owner.clone()),
                    guard.reservation.as_ref().and_then(|r| r.lease_id.clone()),
                )
            };
            let mut body = json!({});
            if let Some(o) = owner {
                body["owner"] = json!(o);
            }
            if let Some(l) = lease_id {
                body["lease_id"] = json!(l);
            }
            let resp = req
                .timeout(Duration::from_secs(20))
                .json(&body)
                .send()
                .await
                .map_err(|err| {
                    let mut guard = self.inner.lock();
                    guard.last_operation_outcome = Some("GATEWAY_UNAVAILABLE".into());
                    guard.last_operation_reason =
                        Some(format!("Fabric gateway unreachable: {err}"));
                    anyhow!("GATEWAY_UNAVAILABLE: cannot reach lia-model-gateway Fabric ({err})")
                })?;
            let status_code = resp.status();
            let doc: Value = resp
                .json()
                .await
                .context("Invalid JSON from Fabric POST /v1/resources/resume")?;
            let outcome = doc["outcome"].as_str().unwrap_or("UNKNOWN").to_string();
            let reason_str = doc["reason"].as_str().unwrap_or("").to_string();
            if !status_code.is_success() {
                let mut guard = self.inner.lock();
                guard.last_operation_outcome = Some(outcome.clone());
                guard.last_operation_reason = if reason_str.is_empty() {
                    None
                } else {
                    Some(reason_str.clone())
                };
                bail!("{outcome}: {reason_str}");
            }
            {
                let mut guard = self.inner.lock();
                guard.reservation = None;
                guard.last_activity = Instant::now();
                guard.state = ResourceState::Available;
                guard.last_operation_outcome = Some(outcome);
                guard.last_operation_reason = None;
                push_event(
                    &mut guard,
                    "ai_resumed",
                    "Studio reservation cleared via Fabric; local AI readmitted (no autoload)",
                );
                let _ = self.persist_locked(&mut guard);
            }
            return Ok(self.status().await);
        }

        {
            let mut guard = self.inner.lock();
            guard.reservation = None;
            guard.last_activity = Instant::now();
            guard.state = if guard.active_requests > 0 {
                ResourceState::InferenceActive
            } else {
                ResourceState::Available
            };
            push_event(
                &mut guard,
                "ai_resumed",
                "Studio reservation cleared; local AI admission available",
            );
            self.persist_locked(&mut guard)?;
        }
        Ok(self.status().await)
    }

    async fn unload_ollama(&self) -> RuntimeActionResult {
        let ps_url = format!("{}/api/ps", self.endpoints.ollama_url.trim_end_matches('/'));
        let resp = match self.http().get(&ps_url).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                return RuntimeActionResult {
                    runtime: "ollama".into(),
                    status: "error".into(),
                    models_unloaded: vec![],
                    detail: format!("GET /api/ps returned HTTP {}", r.status()),
                };
            }
            Err(_) => {
                return RuntimeActionResult {
                    runtime: "ollama".into(),
                    status: "already_idle".into(),
                    models_unloaded: vec![],
                    detail: "Ollama endpoint unreachable or inactive".into(),
                };
            }
        };

        let val: Value = match resp.json().await {
            Ok(v) => v,
            Err(err) => {
                return RuntimeActionResult {
                    runtime: "ollama".into(),
                    status: "error".into(),
                    models_unloaded: vec![],
                    detail: format!("Invalid /api/ps JSON: {err}"),
                };
            }
        };

        let models: Vec<String> = val["models"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m["name"].as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        if models.is_empty() {
            return RuntimeActionResult {
                runtime: "ollama".into(),
                status: "already_idle".into(),
                models_unloaded: vec![],
                detail: "No resident Ollama models".into(),
            };
        }

        let gen_url = format!(
            "{}/api/generate",
            self.endpoints.ollama_url.trim_end_matches('/')
        );
        let mut unloaded = Vec::new();
        for model in &models {
            let res = self
                .http()
                .post(&gen_url)
                .json(&json!({ "model": model, "keep_alive": 0 }))
                .send()
                .await;
            if let Ok(r) = res {
                if r.status().is_success() {
                    unloaded.push(model.clone());
                }
            }
        }

        // Confirm real unloading via GET /api/ps (never trust HTTP 200 blindly).
        tokio::time::sleep(Duration::from_millis(250)).await;
        let remaining = self.query_ollama_resident_models().await.len();

        if remaining == 0 {
            RuntimeActionResult {
                runtime: "ollama".into(),
                status: "unloaded".into(),
                models_unloaded: unloaded,
                detail: "Confirmed 0 resident models via /api/ps".into(),
            }
        } else {
            RuntimeActionResult {
                runtime: "ollama".into(),
                status: "error".into(),
                models_unloaded: unloaded,
                detail: format!("{remaining} model(s) still resident after keep_alive=0"),
            }
        }
    }

    async fn unload_polystrata(&self) -> RuntimeActionResult {
        let base = self.endpoints.polystrata_url.trim_end_matches('/');
        let models_url = format!("{base}/api/models");
        let resp = match self.http().get(&models_url).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => {
                return RuntimeActionResult {
                    runtime: "polystrata".into(),
                    status: "already_idle".into(),
                    models_unloaded: vec![],
                    detail: "PolyStrata backend inactive".into(),
                };
            }
        };

        let val: Value = resp.json().await.unwrap_or(Value::Null);
        let loaded_models: Vec<String> = val
            .as_array()
            .or_else(|| val["models"].as_array())
            .map(|arr| {
                arr.iter()
                    .filter(|m| m["status"].as_str() == Some("loaded"))
                    .filter_map(|m| {
                        m["name"]
                            .as_str()
                            .or(m["id"].as_str())
                            .map(|s| s.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();

        if loaded_models.is_empty() {
            return RuntimeActionResult {
                runtime: "polystrata".into(),
                status: "already_idle".into(),
                models_unloaded: vec![],
                detail: "PolyStrata has no loaded engine".into(),
            };
        }

        let unload_url = format!("{base}/api/models/unload");
        match self.http().post(&unload_url).json(&json!({})).send().await {
            Ok(r) if r.status().is_success() => RuntimeActionResult {
                runtime: "polystrata".into(),
                status: "unloaded".into(),
                models_unloaded: loaded_models,
                detail: "PolyStrata engine unloaded via POST /api/models/unload".into(),
            },
            Ok(r) => RuntimeActionResult {
                runtime: "polystrata".into(),
                status: "error".into(),
                models_unloaded: vec![],
                detail: format!("POST /api/models/unload returned HTTP {}", r.status()),
            },
            Err(err) => RuntimeActionResult {
                runtime: "polystrata".into(),
                status: "error".into(),
                models_unloaded: vec![],
                detail: format!("PolyStrata unload failed: {err}"),
            },
        }
    }

    async fn unload_llama(&self) -> RuntimeActionResult {
        let base = self.endpoints.llama_url.trim_end_matches('/');
        let health_url = format!("{base}/health");
        match self.http().get(&health_url).send().await {
            Ok(r) if r.status().is_success() => {}
            _ => {
                return RuntimeActionResult {
                    runtime: "llama.cpp".into(),
                    status: "already_idle".into(),
                    models_unloaded: vec![],
                    detail: "llama.cpp server inactive".into(),
                };
            }
        }

        let unload_url = format!("{base}/models/unload");
        if let Ok(r) = self.http().post(&unload_url).json(&json!({})).send().await {
            if r.status().is_success() {
                return RuntimeActionResult {
                    runtime: "llama.cpp".into(),
                    status: "unloaded".into(),
                    models_unloaded: vec!["llama.cpp:active".into()],
                    detail: "Unloaded via POST /models/unload".into(),
                };
            }
        }

        // Single Model Mode fallback: controlled stop of the fixed user unit lia-local-llm.service only.
        match Command::new("systemctl")
            .args(["--user", "stop", "lia-local-llm.service"])
            .status()
        {
            Ok(st) if st.success() => {
                // Physical verification: never claim "unloaded" if llama.cpp still responds!
                let still_alive = self
                    .http()
                    .get(&health_url)
                    .timeout(Duration::from_millis(TELEMETRY_PROBE_TIMEOUT_MS))
                    .send()
                    .await
                    .map(|r| r.status().is_success())
                    .unwrap_or(false);
                if still_alive {
                    RuntimeActionResult {
                        runtime: "llama.cpp".into(),
                        status: "error".into(),
                        models_unloaded: vec![],
                        detail: "UNLOAD_UNVERIFIED: llama.cpp still responding after stop (governed by lia-model-gateway Fabric)".into(),
                    }
                } else {
                    RuntimeActionResult {
                        runtime: "llama.cpp".into(),
                        status: "unloaded".into(),
                        models_unloaded: vec!["lia-local-llm.service".into()],
                        detail: "Stopped managed unit lia-local-llm.service (verified offline)"
                            .into(),
                    }
                }
            }
            Ok(st) => RuntimeActionResult {
                runtime: "llama.cpp".into(),
                status: "error".into(),
                models_unloaded: vec![],
                detail: format!("systemctl --user stop lia-local-llm.service exited {st}"),
            },
            Err(err) => RuntimeActionResult {
                runtime: "llama.cpp".into(),
                status: "error".into(),
                models_unloaded: vec![],
                detail: format!("Failed to stop lia-local-llm.service: {err}"),
            },
        }
    }

    async fn query_ollama_resident_models(&self) -> Vec<ResidentModelInfo> {
        let ps_url = format!("{}/api/ps", self.endpoints.ollama_url.trim_end_matches('/'));
        let Ok(resp) = self
            .http()
            .get(&ps_url)
            .timeout(Duration::from_millis(TELEMETRY_PROBE_TIMEOUT_MS))
            .send()
            .await
        else {
            return vec![];
        };
        if !resp.status().is_success() {
            return vec![];
        }
        let Ok(val) = resp.json::<Value>().await else {
            return vec![];
        };
        val["models"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| {
                        let name = m["name"].as_str()?.to_string();
                        let size_mib = m["size_vram"]
                            .as_u64()
                            .or_else(|| m["size"].as_u64())
                            .map(|b| b / (1024 * 1024));
                        Some(ResidentModelInfo {
                            runtime: "ollama".into(),
                            model: name,
                            size_mib,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn query_polystrata_resident_models(&self) -> Vec<ResidentModelInfo> {
        let base = self.endpoints.polystrata_url.trim_end_matches('/');
        let timeout = Duration::from_millis(TELEMETRY_PROBE_TIMEOUT_MS);
        let models_url = format!("{base}/v1/models");
        if let Ok(resp) = self.http().get(&models_url).timeout(timeout).send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<Value>().await {
                    let parsed = parse_openai_or_runtime_models(&val, "polystrata");
                    if !parsed.is_empty() {
                        return parsed;
                    }
                }
            }
        }
        let health_url = format!("{base}/health");
        if let Ok(resp) = self.http().get(&health_url).timeout(timeout).send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<Value>().await {
                    if let Some(model) = val["model"]
                        .as_str()
                        .or_else(|| val["active_model"].as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        return vec![ResidentModelInfo {
                            runtime: "polystrata".into(),
                            model: model.to_string(),
                            size_mib: None,
                        }];
                    }
                }
            }
        }
        vec![]
    }

    async fn query_llama_resident_models(&self) -> Vec<ResidentModelInfo> {
        let base = self.endpoints.llama_url.trim_end_matches('/');
        let timeout = Duration::from_millis(TELEMETRY_PROBE_TIMEOUT_MS);
        let models_url = format!("{base}/v1/models");
        if let Ok(resp) = self.http().get(&models_url).timeout(timeout).send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<Value>().await {
                    let parsed = parse_openai_or_runtime_models(&val, "llama.cpp");
                    if !parsed.is_empty() {
                        return parsed;
                    }
                }
            }
        }
        let health_url = format!("{base}/health");
        if let Ok(resp) = self.http().get(&health_url).timeout(timeout).send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<Value>().await {
                    if val["status"].as_str() == Some("ok") {
                        return vec![ResidentModelInfo {
                            runtime: "llama.cpp".into(),
                            model: "llama.cpp:active".into(),
                            size_mib: None,
                        }];
                    }
                }
            }
        }
        vec![]
    }

    async fn collect_telemetry(&self) -> TelemetrySnapshot {
        let gpu = read_nvidia_gpu_telemetry();
        let (ram_total_mib, ram_available_mib) = read_proc_meminfo();
        let inference_pss_mib = read_inference_pss_mib();
        let (ollama_models, poly_models, llama_models) = tokio::join!(
            self.query_ollama_resident_models(),
            self.query_polystrata_resident_models(),
            self.query_llama_resident_models(),
        );
        let mut resident_models = ollama_models;
        resident_models.extend(poly_models);
        resident_models.extend(llama_models);

        TelemetrySnapshot {
            gpu_name: gpu.name,
            vram_total_mib: gpu.total_mib,
            vram_used_mib: gpu.used_mib,
            vram_free_mib: gpu.free_mib,
            gpu_util_pct: gpu.util_pct,
            ram_total_mib,
            ram_available_mib,
            inference_pss_mib,
            resident_models,
            measured_at: chrono::Utc::now().to_rfc3339(),
        }
    }
}

fn push_event(state: &mut InnerState, event: &str, detail: impl Into<String>) {
    state.events.push(ResourceEvent {
        timestamp: chrono::Utc::now().to_rfc3339(),
        event: event.to_string(),
        state: state.state,
        detail: detail.into(),
    });
    if state.events.len() > 50 {
        let overflow = state.events.len() - 50;
        state.events.drain(0..overflow);
    }
}

fn load_persisted_state_fail_closed(
    path: &Path,
) -> (
    ResourceState,
    Option<ReservationInfo>,
    Option<u64>,
    i64,
    i64,
    Vec<RuntimeActionResult>,
) {
    if !path.exists() {
        return (ResourceState::Available, None, Some(300), 0, 0, vec![]);
    }
    match fs::read_to_string(path).and_then(|raw| {
        serde_json::from_str::<PersistedResourceState>(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }) {
        Ok(p) => {
            // Preserve StudioReserved across controller restarts; normalize transient states safely.
            let state = match p.state {
                ResourceState::StudioReserved => ResourceState::StudioReserved,
                ResourceState::Draining | ResourceState::Unloading => {
                    if p.reservation.is_some() {
                        ResourceState::StudioReserved
                    } else {
                        ResourceState::Error
                    }
                }
                ResourceState::InferenceActive => ResourceState::Available,
                other => other,
            };
            (
                state,
                p.reservation,
                p.idle_unload_seconds,
                p.last_reclaimed_vram_mib,
                p.last_reclaimed_ram_mib,
                p.last_results,
            )
        }
        Err(_) => {
            // Fail-closed when persisted reservation file is corrupted or inconsistent.
            (ResourceState::Error, None, Some(300), 0, 0, vec![])
        }
    }
}

fn persist_state_atomic(path: &Path, state: &InnerState) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let persisted = PersistedResourceState {
        state: state.state,
        reservation: state.reservation.clone(),
        idle_unload_seconds: state.idle_unload_seconds,
        last_reclaimed_vram_mib: state.last_reclaimed_vram_mib,
        last_reclaimed_ram_mib: state.last_reclaimed_ram_mib,
        last_results: state.last_results.clone(),
    };
    let payload = serde_json::to_string_pretty(&persisted)?;
    let tmp = parent.join(format!(".resource_state.{}.tmp", uuid::Uuid::new_v4()));
    {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)?;
        f.write_all(payload.as_bytes())?;
        f.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path).context("Failed to atomically persist resource_state.json")?;
    Ok(())
}

fn parse_openai_or_runtime_models(val: &Value, runtime: &str) -> Vec<ResidentModelInfo> {
    let arr = val["data"]
        .as_array()
        .or_else(|| val["models"].as_array())
        .or_else(|| val.as_array());
    let Some(items) = arr else {
        return vec![];
    };
    items
        .iter()
        .filter(|m| m["status"].as_str() != Some("unloaded"))
        .filter_map(|m| {
            let name = m["id"]
                .as_str()
                .or_else(|| m["name"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let size_mib = m["size_vram"]
                .as_u64()
                .or_else(|| m["size"].as_u64())
                .map(|b| b / (1024 * 1024));
            Some(ResidentModelInfo {
                runtime: runtime.to_string(),
                model: name.to_string(),
                size_mib,
            })
        })
        .collect()
}

pub fn reconcile_physical_logical_state(
    state: ResourceState,
    resident_models: &[ResidentModelInfo],
    active_gpu_pids: &[String],
) -> Option<String> {
    if !matches!(
        state,
        ResourceState::Released | ResourceState::StudioReserved
    ) {
        return None;
    }
    if resident_models.is_empty() && active_gpu_pids.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    if !resident_models.is_empty() {
        let names = resident_models
            .iter()
            .map(|m| format!("{}:{}", m.runtime, m.model))
            .collect::<Vec<_>>()
            .join(", ");
        parts.push(format!(
            "{} resident model(s) still loaded ({names})",
            resident_models.len()
        ));
    }
    if !active_gpu_pids.is_empty() {
        parts.push(format!(
            "{} active AI GPU process(es) ({})",
            active_gpu_pids.len(),
            active_gpu_pids.join(", ")
        ));
    }
    Some(format!(
        "PHYSICAL_LOGICAL_DRIFT: logical state is {state}, but {}",
        parts.join(" and ")
    ))
}

pub fn parse_nvidia_compute_apps(content: &str) -> Vec<String> {
    let mut active = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        if parts.len() < 2 {
            continue;
        }
        let pid = parts[0];
        let proc_name = parts[1];
        let lower = proc_name.to_ascii_lowercase();
        let is_ai_runtime = lower.contains("ollama")
            || lower.contains("llama")
            || lower.contains("polystrata")
            || lower.contains("strata");
        if is_ai_runtime {
            let mem = parts.get(2).copied().unwrap_or("?");
            active.push(format!("{proc_name} (pid={pid}, vram={mem}MiB)"));
        }
    }
    active
}

fn read_active_ai_gpu_pids() -> Vec<String> {
    let Ok(out) = Command::new("nvidia-smi")
        .args([
            "--query-compute-apps=pid,process_name,used_gpu_memory",
            "--format=csv,noheader,nounits",
        ])
        .output()
    else {
        return vec![];
    };
    if !out.status.success() {
        return vec![];
    }
    parse_nvidia_compute_apps(&String::from_utf8_lossy(&out.stdout))
}

#[derive(Default)]
struct GpuTelemetry {
    name: Option<String>,
    total_mib: Option<u64>,
    used_mib: Option<u64>,
    free_mib: Option<u64>,
    util_pct: Option<u64>,
}

fn read_nvidia_gpu_telemetry() -> GpuTelemetry {
    let Ok(out) = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total,memory.used,memory.free,utilization.gpu",
            "--format=csv,noheader,nounits",
        ])
        .output()
    else {
        return GpuTelemetry::default();
    };
    if !out.status.success() {
        return GpuTelemetry::default();
    }
    let line = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .to_string();
    let parts: Vec<&str> = line.split(',').map(str::trim).collect();
    if parts.len() < 5 {
        return GpuTelemetry::default();
    }
    GpuTelemetry {
        name: Some(parts[0].to_string()),
        total_mib: parts[1].parse::<u64>().ok(),
        used_mib: parts[2].parse::<u64>().ok(),
        free_mib: parts[3].parse::<u64>().ok(),
        util_pct: parts[4].parse::<u64>().ok(),
    }
}

pub fn parse_proc_meminfo(content: &str) -> (u64, u64) {
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
        }
    }
    (total_kb / 1024, avail_kb / 1024)
}

fn read_proc_meminfo() -> (u64, u64) {
    fs::read_to_string("/proc/meminfo")
        .map(|c| parse_proc_meminfo(&c))
        .unwrap_or((0, 0))
}

pub fn parse_smaps_pss_kb(content: &str) -> u64 {
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("Pss:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
        }
    }
    0
}

fn read_inference_pss_mib() -> u64 {
    let Ok(entries) = fs::read_dir("/proc") else {
        return 0;
    };
    let mut total_kb = 0u64;
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let pid_str = fname.to_string_lossy();
        if !pid_str.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let cmdline_path = entry.path().join("cmdline");
        let Ok(raw_cmd) = fs::read(&cmdline_path) else {
            continue;
        };
        let cmd = String::from_utf8_lossy(&raw_cmd).to_ascii_lowercase();
        let is_managed_runtime = cmd.contains("ollama")
            || cmd.contains("llama-server")
            || cmd.contains("polystrata")
            || cmd.contains("strata");
        if !is_managed_runtime {
            continue;
        }
        if let Ok(rollup) = fs::read_to_string(entry.path().join("smaps_rollup")) {
            total_kb = total_kb.saturating_add(parse_smaps_pss_kb(&rollup));
        }
    }
    total_kb / 1024
}

fn read_gpu_name_quick() -> Option<String> {
    let out = Command::new("nvidia-smi")
        .args(["--query-gpu=name", "--format=csv,noheader"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_meminfo_and_pss_parsers() {
        let mem = "MemTotal:       24540788 kB\nMemFree:         3108124 kB\nMemAvailable:   15072908 kB\n";
        let (total, avail) = parse_proc_meminfo(mem);
        assert_eq!(total, 24540788 / 1024);
        assert_eq!(avail, 15072908 / 1024);

        let smaps = "Rss:              102400 kB\nPss:               65536 kB\n";
        assert_eq!(parse_smaps_pss_kb(smaps), 65536);
    }

    #[test]
    fn test_fail_closed_on_corrupted_state_file() {
        let dir = std::env::temp_dir().join(format!("lia_res_corrupt_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("resource_state.json"), "{corrupted-json").unwrap();

        let ctrl = ResourceController::new(&dir);
        let err = ctrl.try_admit_inference().err().unwrap();
        assert_eq!(err.0, ResourceState::Error);
        assert!(err.1.contains("FAIL_CLOSED"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_studio_reservation_persists_across_restart_and_blocks_inference() {
        let dir = std::env::temp_dir().join(format!("lia_res_persist_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let dead_endpoints = RuntimeEndpoints {
            ollama_url: "http://127.0.0.1:19991".into(),
            polystrata_url: "http://127.0.0.1:19992".into(),
            llama_url: "http://127.0.0.1:19993".into(),
            gateway_url: None,
            gateway_api_key: None,
        };

        let ctrl = ResourceController::with_endpoints(&dir, dead_endpoints.clone());
        let snap = ctrl
            .reserve_studio("lia-studio", "render_job", Some("job-42".into()), 1000)
            .await
            .unwrap();
        assert_eq!(snap.state, ResourceState::StudioReserved);

        // Admission must be rejected while reserved.
        let denied = ctrl.try_admit_inference().err().unwrap();
        assert_eq!(denied.0, ResourceState::StudioReserved);
        assert!(denied.1.contains("GPU_STUDIO_RESERVED"));

        // Simulate controller restart: reservation must persist!
        let ctrl_restarted = ResourceController::with_endpoints(&dir, dead_endpoints);
        let denied_after = ctrl_restarted.try_admit_inference().err().unwrap();
        assert_eq!(denied_after.0, ResourceState::StudioReserved);

        // Resume restores admission.
        let resumed = ctrl_restarted.resume_ai().await.unwrap();
        assert_eq!(resumed.state, ResourceState::Available);
        assert!(ctrl_restarted.try_admit_inference().is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_default_fabric_urls_match_unified_runtime() {
        assert_eq!(DEFAULT_OLLAMA_URL, "http://127.0.0.1:11434");
        assert_eq!(DEFAULT_POLYSTRATA_URL, "http://127.0.0.1:18090");
        assert_eq!(DEFAULT_LLAMA_URL, "http://127.0.0.1:18085");
    }

    #[test]
    fn test_is_idle_unload_due_conditions() {
        let dir = std::env::temp_dir().join(format!("lia_res_idle_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let ctrl = ResourceController::new(&dir);

        // Immediately after init, idle threshold (300s) has not elapsed.
        assert!(!ctrl.is_idle_unload_due());

        // Disabled when idle_unload_seconds is None or 0.
        ctrl.set_idle_unload_seconds(None).unwrap();
        assert!(!ctrl.is_idle_unload_due());
        ctrl.set_idle_unload_seconds(Some(0)).unwrap();
        assert!(!ctrl.is_idle_unload_due());

        // Due when idle_unload_seconds > 0, active_requests == 0, state == Available, and elapsed.
        ctrl.set_idle_unload_seconds(Some(10)).unwrap();
        if let Some(past) = Instant::now().checked_sub(Duration::from_secs(30)) {
            ctrl.inner.lock().last_activity = past;
            assert!(ctrl.is_idle_unload_due());

            // Active inference blocks idle unload.
            let guard = ctrl.try_admit_inference().unwrap();
            ctrl.inner.lock().last_activity = past;
            assert!(!ctrl.is_idle_unload_due());
            drop(guard);

            // Dropping guard refreshes last_activity.
            assert!(!ctrl.is_idle_unload_due());

            // Non-Available states (e.g. Released) are not due for idle unload.
            {
                let mut inner = ctrl.inner.lock();
                inner.state = ResourceState::Released;
                inner.last_activity = past;
            }
            assert!(!ctrl.is_idle_unload_due());
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_physical_logical_reconciliation_and_disk_reload() {
        let models = vec![ResidentModelInfo {
            runtime: "ollama".into(),
            model: "qwen3:8b".into(),
            size_mib: Some(5120),
        }];
        let gpu_pids = parse_nvidia_compute_apps(
            "1234, /usr/bin/llama-server, 4096\n5678, /usr/bin/Xorg, 128\n",
        );
        assert_eq!(gpu_pids.len(), 1);
        assert!(gpu_pids[0].contains("llama-server"));

        // Available state has no drift warning even with resident models.
        let no_warn =
            reconcile_physical_logical_state(ResourceState::Available, &models, &gpu_pids);
        assert!(no_warn.is_none());

        // Released / StudioReserved with resident models or AI GPU PIDs surfaces a warning.
        let warn_released =
            reconcile_physical_logical_state(ResourceState::Released, &models, &[]).unwrap();
        assert!(warn_released.contains("PHYSICAL_LOGICAL_DRIFT"));
        assert!(warn_released.contains("qwen3:8b"));

        let warn_studio =
            reconcile_physical_logical_state(ResourceState::StudioReserved, &[], &gpu_pids)
                .unwrap();
        assert!(warn_studio.contains("PHYSICAL_LOGICAL_DRIFT"));
        assert!(warn_studio.contains("llama-server"));

        // Clean Released state with no models and no AI GPU PIDs has no warning.
        assert!(reconcile_physical_logical_state(ResourceState::Released, &[], &[]).is_none());

        // Cross-process disk reload updates state when resource_state.json is newer.
        let dir = std::env::temp_dir().join(format!("lia_res_reload_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let ctrl = ResourceController::new(&dir);
        assert_eq!(ctrl.current_state(), ResourceState::Available);

        let persisted = PersistedResourceState {
            state: ResourceState::StudioReserved,
            reservation: Some(ReservationInfo {
                owner: "cli".into(),
                reason: "studio".into(),
                job_id: None,
                lease_id: None,
                reserved_at: chrono::Utc::now().to_rfc3339(),
            }),
            idle_unload_seconds: Some(120),
            last_reclaimed_vram_mib: 0,
            last_reclaimed_ram_mib: 0,
            last_results: vec![],
        };
        fs::write(
            dir.join("resource_state.json"),
            serde_json::to_string_pretty(&persisted).unwrap(),
        )
        .unwrap();
        ctrl.reload_state_if_disk_newer();
        assert_eq!(ctrl.current_state(), ResourceState::StudioReserved);

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_fabric_resource_delegation_contract() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let busy_mode = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let busy_flag = busy_mode.clone();

        tokio::spawn(async move {
            for _ in 0..8 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");
                let (status_line, body) = if first_line.starts_with("GET /v1/resources ") {
                    (
                        "HTTP/1.1 200 OK",
                        json!({
                            "schema": "lia-fabric-resources/1",
                            "authority": "lia-local-fabric",
                            "sampled_at": "2026-12-07T00:00:00Z",
                            "gateway": {"state": "RESIDENT", "active_request": false, "idle_seconds": 60},
                            "reservation": {"active": false},
                            "runtimes": {
                                "llama.cpp": {"residency": "RESIDENT", "model": "hermes4-local", "vram_mib": 9600, "rss_mib": 1024}
                            },
                            "managed": {"vram_mib": 9600, "ram_mib": 1024},
                            "physical": {"vram_total_mib": 16311, "vram_used_mib": 10600, "vram_free_mib": 5711, "gpu_util_pct": 1, "ram_total_mib": 23965, "ram_available_mib": 14000}
                        })
                        .to_string(),
                    )
                } else if first_line.starts_with("POST /v1/resources/release ") {
                    if busy_flag.load(std::sync::atomic::Ordering::Relaxed) {
                        (
                            "HTTP/1.1 409 Conflict",
                            json!({"outcome": "BUSY", "reason": "ACTIVE_REQUEST"}).to_string(),
                        )
                    } else {
                        (
                            "HTTP/1.1 200 OK",
                            json!({
                                "outcome": "RESOURCE_RELEASE_VERIFIED",
                                "request": "REQUEST_ACCEPTED",
                                "execution": "UNLOAD_EXECUTED",
                                "released": {"runtime": "llama.cpp", "model": "hermes4-local", "vram_mib": 9600, "ram_mib": 1024},
                                "physical": {
                                    "before": {"vram_used_mib": 10600, "ram_available_mib": 14000},
                                    "after": {"vram_used_mib": 1000, "ram_available_mib": 15024}
                                }
                            })
                            .to_string(),
                        )
                    }
                } else if first_line.starts_with("POST /v1/resources/reserve ") {
                    (
                        "HTTP/1.1 200 OK",
                        json!({
                            "outcome": "STUDIO_RESERVED",
                            "lease_id": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                            "released": {"runtime": "llama.cpp", "model": "hermes4-local", "vram_mib": 9600, "ram_mib": 1024}
                        })
                        .to_string(),
                    )
                } else {
                    (
                        "HTTP/1.1 200 OK",
                        json!({"outcome": "RESERVATION_RELEASED", "model_loaded": false})
                            .to_string(),
                    )
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let dir = std::env::temp_dir().join(format!("lia_res_fab_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let ctrl = ResourceController::with_endpoints(
            &dir,
            RuntimeEndpoints {
                ollama_url: "http://127.0.0.1:19991".into(),
                polystrata_url: "http://127.0.0.1:19992".into(),
                llama_url: "http://127.0.0.1:19993".into(),
                gateway_url: Some(format!("http://{addr}")),
                gateway_api_key: Some("test-key".into()),
            },
        );

        // 1. Status reflects canonical Fabric resident model.
        let st = ctrl.status().await;
        assert_eq!(st.authority.as_deref(), Some("lia-local-fabric"));
        assert_eq!(st.telemetry.resident_models.len(), 1);
        assert_eq!(st.telemetry.resident_models[0].model, "hermes4-local");

        // 2. BUSY refusal must NOT report unloaded.
        busy_mode.store(true, std::sync::atomic::Ordering::Relaxed);
        let err = ctrl.release_resources(1000).await.unwrap_err();
        assert!(err.to_string().contains("BUSY"));
        assert_ne!(ctrl.inner.lock().last_results[0].status, "unloaded");

        // 3. Verified release records real reclaimed VRAM/RAM.
        busy_mode.store(false, std::sync::atomic::Ordering::Relaxed);
        let rel = ctrl.release_resources(1000).await.unwrap();
        assert_eq!(rel.last_reclaimed_vram_mib, 9600);
        assert_eq!(rel.last_reclaimed_ram_mib, 1024);
        assert_eq!(
            rel.operation_outcome.as_deref(),
            Some("RESOURCE_RELEASE_VERIFIED")
        );

        // 4. Studio reserve + resume pass through Fabric.
        let _ = ctrl
            .reserve_studio("lia-studio", "render", None, 1000)
            .await
            .unwrap();
        let _ = ctrl.resume_ai().await.unwrap();

        let _ = fs::remove_dir_all(&dir);
    }
}
