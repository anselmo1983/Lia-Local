use anyhow::{bail, Context, Result};
use parking_lot::Mutex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";
pub const DEFAULT_POLYSTRATA_URL: &str = "http://127.0.0.1:18089";
pub const DEFAULT_LLAMA_URL: &str = "http://127.0.0.1:11435";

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
}

#[derive(Debug, Clone)]
pub struct RuntimeEndpoints {
    pub ollama_url: String,
    pub polystrata_url: String,
    pub llama_url: String,
}

impl Default for RuntimeEndpoints {
    fn default() -> Self {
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
    events: Vec<ResourceEvent>,
}

#[derive(Clone)]
pub struct ResourceController {
    state_file: PathBuf,
    endpoints: RuntimeEndpoints,
    http: Client,
    inner: Arc<Mutex<InnerState>>,
}

pub struct AdmissionGuard {
    inner: Arc<Mutex<InnerState>>,
}

impl Drop for AdmissionGuard {
    fn drop(&mut self) {
        let mut guard = self.inner.lock();
        guard.active_requests = guard.active_requests.saturating_sub(1);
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
        let http = Client::builder()
            .timeout(Duration::from_secs(6))
            .no_proxy()
            .build()
            .unwrap_or_else(|_| Client::new());

        let (state, reservation, idle_unload_seconds, reclaimed_vram, reclaimed_ram, last_results) =
            load_persisted_state_fail_closed(&state_file);

        let initial_event = ResourceEvent {
            timestamp: chrono::Utc::now().to_rfc3339(),
            event: "controller_init".into(),
            state,
            detail: "Resource controller initialized".into(),
        };

        Self {
            state_file,
            endpoints,
            http,
            inner: Arc::new(Mutex::new(InnerState {
                state,
                active_requests: 0,
                reservation,
                idle_unload_seconds,
                last_reclaimed_vram_mib: reclaimed_vram,
                last_reclaimed_ram_mib: reclaimed_ram,
                last_results,
                events: vec![initial_event],
            })),
        }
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
        push_event(
            &mut guard,
            "policy_updated",
            format!("idle_unload_seconds={seconds:?}"),
        );
        persist_state_atomic(&self.state_file, &guard)
    }

    pub fn current_state(&self) -> ResourceState {
        self.inner.lock().state
    }

    pub fn recent_events(&self) -> Vec<ResourceEvent> {
        self.inner.lock().events.clone()
    }

    pub async fn status(&self) -> ResourceStatusSnapshot {
        let telemetry = self.collect_telemetry().await;
        let guard = self.inner.lock();
        ResourceStatusSnapshot {
            state: guard.state,
            active_requests: guard.active_requests,
            reservation: guard.reservation.clone(),
            idle_unload_seconds: guard.idle_unload_seconds,
            last_reclaimed_vram_mib: guard.last_reclaimed_vram_mib,
            last_reclaimed_ram_mib: guard.last_reclaimed_ram_mib,
            last_results: guard.last_results.clone(),
            telemetry,
        }
    }

    pub async fn release_resources(&self, drain_timeout_ms: u64) -> Result<ResourceStatusSnapshot> {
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
            let _ = persist_state_atomic(&self.state_file, &guard);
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
            reserved_at: chrono::Utc::now().to_rfc3339(),
        };

        {
            let mut guard = self.inner.lock();
            guard.reservation = Some(reservation.clone());
            push_event(
                &mut guard,
                "studio_reserve_requested",
                format!("owner={} reason={}", reservation.owner, reservation.reason),
            );
            persist_state_atomic(&self.state_file, &guard)?;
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
                let _ = persist_state_atomic(&self.state_file, &guard);
            }
        }
        Ok(ResourceStatusSnapshot {
            state: self.inner.lock().state,
            ..snap
        })
    }

    pub async fn resume_ai(&self) -> Result<ResourceStatusSnapshot> {
        {
            let mut guard = self.inner.lock();
            guard.reservation = None;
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
            persist_state_atomic(&self.state_file, &guard)?;
        }
        Ok(self.status().await)
    }

    async fn unload_ollama(&self) -> RuntimeActionResult {
        let ps_url = format!("{}/api/ps", self.endpoints.ollama_url.trim_end_matches('/'));
        let resp = match self.http.get(&ps_url).send().await {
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
                .http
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
        let resp = match self.http.get(&models_url).send().await {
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
        match self.http.post(&unload_url).json(&json!({})).send().await {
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
        match self.http.get(&health_url).send().await {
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
        if let Ok(r) = self.http.post(&unload_url).json(&json!({})).send().await {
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
            Ok(st) if st.success() => RuntimeActionResult {
                runtime: "llama.cpp".into(),
                status: "unloaded".into(),
                models_unloaded: vec!["lia-local-llm.service".into()],
                detail: "Stopped managed unit lia-local-llm.service".into(),
            },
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
        let Ok(resp) = self.http.get(&ps_url).send().await else {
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

    async fn collect_telemetry(&self) -> TelemetrySnapshot {
        let gpu = read_nvidia_gpu_telemetry();
        let (ram_total_mib, ram_available_mib) = read_proc_meminfo();
        let inference_pss_mib = read_inference_pss_mib();
        let resident_models = self.query_ollama_resident_models().await;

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
}
