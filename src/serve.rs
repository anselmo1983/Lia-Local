use crate::{client::*, config::*, function::*, rag::*, utils::*};

use anyhow::{anyhow, bail, Result};
use bytes::Bytes;
use chrono::{Timelike, Utc};
use futures_util::StreamExt;
use http::{Method, Response, StatusCode};
use http_body_util::{combinators::BoxBody, BodyExt, Full, StreamBody};
use hyper::{
    body::{Frame, Incoming},
    service::service_fn,
};
use hyper_util::rt::{TokioExecutor, TokioIo};
use parking_lot::RwLock;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    convert::Infallible,
    fs::OpenOptions,
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, SystemTime},
};
use tokio::{
    net::TcpListener,
    sync::{
        mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender},
        oneshot,
    },
};
use tokio_graceful::Shutdown;
use tokio_stream::wrappers::UnboundedReceiverStream;

const DEFAULT_MODEL_NAME: &str = "default";
const MAX_API_BODY_BYTES: usize = 16 * 1024 * 1024;
const PLAYGROUND_HTML: &[u8] = include_bytes!("../assets/playground.html");
const ARENA_HTML: &[u8] = include_bytes!("../assets/arena.html");

type AppResponse = Response<BoxBody<Bytes, Infallible>>;

pub async fn run(config: GlobalConfig, addr: Option<String>) -> Result<()> {
    let addr = match addr {
        Some(addr) => {
            if let Ok(port) = addr.parse::<u16>() {
                format!("127.0.0.1:{port}")
            } else if let Ok(ip) = addr.parse::<IpAddr>() {
                format!("{ip}:8000")
            } else {
                addr
            }
        }
        None => config.read().serve_addr(),
    };
    let server = Arc::new(Server::new(&config));
    let listener = TcpListener::bind(&addr).await?;
    let stop_server = server.run(listener).await?;
    println!("Chat Completions API: http://{addr}/v1/chat/completions");
    println!("Embeddings API:       http://{addr}/v1/embeddings");
    println!("Rerank API:           http://{addr}/v1/rerank");
    println!("LLM Playground:       http://{addr}/playground");
    println!("LLM Arena:            http://{addr}/arena?num=2");
    shutdown_signal().await;
    let _ = stop_server.send(());
    Ok(())
}

struct Server {
    config: Config,
    models: Vec<Value>,
    roles: Vec<Role>,
    rags: Vec<String>,
    session_token: String,
    resources: crate::resources::ResourceController,
    capability_history: Arc<parking_lot::Mutex<Vec<crate::federation::CapabilityExecutionRecord>>>,
    perf: crate::perf::PerformanceGovernor,
}

impl Server {
    fn new(config: &GlobalConfig) -> Self {
        let mut config = config.read().clone();
        config.functions = Functions::default();
        let mut models = list_all_models(&config);
        let mut default_model = config.model.clone();
        default_model.data_mut().name = DEFAULT_MODEL_NAME.into();
        models.insert(0, &default_model);
        let models: Vec<Value> = models
            .into_iter()
            .enumerate()
            .map(|(i, model)| {
                let id = if i == 0 {
                    DEFAULT_MODEL_NAME.into()
                } else {
                    model.id()
                };
                let mut value = json!(model.data());
                if let Some(value_obj) = value.as_object_mut() {
                    value_obj.insert("id".into(), id.into());
                    value_obj.insert("object".into(), "model".into());
                    value_obj.insert("owned_by".into(), model.client_name().into());
                    value_obj.remove("name");
                }
                value
            })
            .collect();
        let session_token = std::env::var("LIA_SERVE_AUTH_TOKEN")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                std::env::var("AICHAT_SERVE_API_KEY")
                    .ok()
                    .filter(|v| !v.trim().is_empty())
            })
            .unwrap_or_else(|| {
                format!(
                    "{}{}",
                    uuid::Uuid::new_v4().simple(),
                    uuid::Uuid::new_v4().simple()
                )
            });
        let resources = crate::resources::ResourceController::new(&Config::config_dir());
        Self {
            config,
            models,
            roles: Config::all_roles(),
            rags: Config::list_rags(),
            session_token,
            resources,
            capability_history: Arc::new(parking_lot::Mutex::new(Vec::new())),
            perf: crate::perf::PerformanceGovernor::new(),
        }
    }

    async fn run(self: Arc<Self>, listener: TcpListener) -> Result<oneshot::Sender<()>> {
        let (tx, rx) = oneshot::channel();
        tokio::spawn(async move {
            let shutdown = Shutdown::new(async { rx.await.unwrap_or_default() });
            let guard = shutdown.guard_weak();

            loop {
                tokio::select! {
                    res = listener.accept() => {
                        let Ok((cnx, _)) = res else {
                            continue;
                        };

                        let stream = TokioIo::new(cnx);
                        let server = self.clone();
                        shutdown.spawn_task(async move {
                            let hyper_service = service_fn(move |request: hyper::Request<Incoming>| {
                                server.clone().handle(request)
                            });
                            let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())
                                .serve_connection_with_upgrades(stream, hyper_service)
                                .await;
                        });
                    }
                    _ = guard.cancelled() => {
                        break;
                    }
                }
            }
        });
        Ok(tx)
    }

    async fn handle(
        self: Arc<Self>,
        req: hyper::Request<Incoming>,
    ) -> std::result::Result<AppResponse, hyper::Error> {
        let method = req.method().clone();
        let uri = req.uri().clone();
        let path = uri.path();
        let req_origin = req
            .headers()
            .get(http::header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());

        let protected = is_protected_route(path);
        let html_ui = is_html_ui_route(path);

        if method == Method::OPTIONS {
            let mut res = Response::default();
            *res.status_mut() = StatusCode::NO_CONTENT;
            if protected || html_ui {
                set_security_headers(&mut res);
            } else {
                set_cors_header(&mut res, req_origin.as_deref());
            }
            return Ok(res);
        }

        let exec_path = crate::perf::ExecutionPath::classify_route(path);
        self.perf.record_path(exec_path);
        let mut status = StatusCode::OK;
        let res = if protected {
            if let Err((auth_status, msg)) = self.authorize_protected_request(req.headers()) {
                status = auth_status;
                Err(anyhow!("{msg}"))
            } else if path == "/v1/sessions" && method == Method::GET {
                self.list_sessions_api()
            } else if let Some(rest) = path.strip_prefix("/v1/sessions/") {
                if let Some(name) = rest.strip_suffix("/compress") {
                    if method == Method::POST {
                        self.compress_session_api(name).await
                    } else {
                        status = StatusCode::METHOD_NOT_ALLOWED;
                        Err(anyhow!("Method Not Allowed"))
                    }
                } else if method == Method::GET {
                    self.get_session_api(rest, &mut status)
                } else if method == Method::PUT {
                    self.put_session_api(rest, req, &mut status).await
                } else if method == Method::DELETE {
                    self.delete_session_api(rest, req.headers(), &mut status)
                } else {
                    status = StatusCode::METHOD_NOT_ALLOWED;
                    Err(anyhow!("Method Not Allowed"))
                }
            } else if path == "/v1/roles" {
                self.list_roles()
            } else if path == "/v1/rags" {
                self.list_rags()
            } else if path == "/v1/rags/search" {
                self.search_rag(req, &mut status).await
            } else if path == "/v1/federation/status" && method == Method::GET {
                self.federation_status_api().await
            } else if path == "/v1/federation/context" && method == Method::POST {
                self.federation_context_api(req, &mut status).await
            } else if path == "/v1/federation/memorize" && method == Method::POST {
                self.federation_memorize_api(req, &mut status).await
            } else if path == "/v1/federation/revoke" && method == Method::POST {
                self.federation_revoke_api(req, &mut status).await
            } else if path == "/v1/federation/sync" && method == Method::POST {
                self.federation_sync_api().await
            } else if path == "/v1/resources/status" && method == Method::GET {
                self.resources_status_api().await
            } else if path == "/v1/resources/release" && method == Method::POST {
                self.resources_release_api(req, &mut status).await
            } else if path == "/v1/resources/reserve" && method == Method::POST {
                self.resources_reserve_api(req, &mut status).await
            } else if path == "/v1/resources/resume" && method == Method::POST {
                self.resources_resume_api().await
            } else if path == "/v1/resources/events" && method == Method::GET {
                self.resources_events_api().await
            } else if path == "/v1/capabilities/discover" && method == Method::GET {
                self.capabilities_discover_api(&mut status).await
            } else if path == "/v1/capabilities/execute" && method == Method::POST {
                self.capabilities_execute_api(req, &mut status).await
            } else if path == "/v1/capabilities/mcp/tools" && method == Method::GET {
                self.capabilities_mcp_tools_api(&mut status).await
            } else if path == "/v1/capabilities/mcp/call" && method == Method::POST {
                self.capabilities_mcp_call_api(req, &mut status).await
            } else if path == "/v1/capabilities/jobs/submit" && method == Method::POST {
                self.capabilities_jobs_submit_api(req, &mut status).await
            } else if let Some(artifact_id) = path
                .strip_prefix("/v1/capabilities/jobs/artifacts/")
                .filter(|id| !id.is_empty() && !id.contains('/') && method == Method::GET)
            {
                let profile = req
                    .uri()
                    .query()
                    .and_then(|q| q.split('&').find_map(|pair| pair.strip_prefix("profile=")))
                    .map(|s| s.to_string());
                self.capabilities_jobs_artifact_api(artifact_id, profile.as_deref(), &mut status)
                    .await
            } else if let Some(run_id) = path
                .strip_prefix("/v1/capabilities/jobs/")
                .and_then(|rest| rest.strip_suffix("/cancel"))
                .filter(|id| !id.is_empty() && !id.contains('/') && method == Method::POST)
            {
                self.capabilities_jobs_cancel_api(run_id, req, &mut status)
                    .await
            } else if let Some(run_id) = path
                .strip_prefix("/v1/capabilities/jobs/")
                .filter(|id| !id.is_empty() && !id.contains('/') && method == Method::GET)
            {
                let profile = req
                    .uri()
                    .query()
                    .and_then(|q| q.split('&').find_map(|pair| pair.strip_prefix("profile=")))
                    .map(|s| s.to_string());
                self.capabilities_jobs_status_api(run_id, profile.as_deref(), &mut status)
                    .await
            } else if path == "/v1/capabilities/a2a/validate" && method == Method::POST {
                self.capabilities_a2a_validate_api(req, &mut status).await
            } else if path == "/v1/capabilities/history" && method == Method::GET {
                self.capabilities_history_api()
            } else if path == "/v1/knowledge/query" && method == Method::POST {
                self.knowledge_query_api(req, &mut status).await
            } else if path == "/v1/knowledge/curation" && method == Method::GET {
                self.knowledge_curation_api(&mut status).await
            } else if path == "/v1/knowledge/curate" && method == Method::POST {
                self.knowledge_curate_api(req, &mut status).await
            } else if path == "/v1/knowledge/revalidate" && method == Method::POST {
                self.knowledge_revalidate_api(req, &mut status).await
            } else if path == "/v1/knowledge/cleanup/dry-run" && method == Method::POST {
                self.knowledge_cleanup_dry_run_api(req, &mut status).await
            } else if path == "/v1/performance/status" && method == Method::GET {
                self.performance_status_api()
            } else if path == "/v1/performance/cache/invalidate" && method == Method::POST {
                self.performance_cache_invalidate_api()
            } else {
                status = StatusCode::NOT_FOUND;
                Err(anyhow!("Not Found"))
            }
        } else if path == "/v1/chat/completions" {
            self.chat_completions(req, &mut status).await
        } else if path == "/v1/embeddings" {
            self.embeddings(req, &mut status).await
        } else if path == "/v1/rerank" {
            self.rerank(req, &mut status).await
        } else if path == "/v1/models" {
            self.list_models()
        } else if path == "/" {
            status = StatusCode::FOUND;
            self.root_redirect()
        } else if path == "/playground" || path == "/playground.html" {
            self.playground_page()
        } else if path == "/arena" || path == "/arena.html" {
            self.arena_page()
        } else {
            status = StatusCode::NOT_FOUND;
            Err(anyhow!("Not Found"))
        };
        let mut res = match res {
            Ok(res) => {
                info!("{method} {uri} {}", status.as_u16());
                res
            }
            Err(err) => {
                if status == StatusCode::OK {
                    status = StatusCode::BAD_REQUEST;
                }
                error!("{method} {uri} {} {err}", status.as_u16());
                ret_err(err)
            }
        };
        *res.status_mut() = status;
        if let Ok(hv) = http::HeaderValue::from_str(exec_path.as_header_value()) {
            res.headers_mut().insert("X-Lia-Execution-Path", hv);
        }
        if protected || html_ui {
            set_security_headers(&mut res);
        } else {
            set_cors_header(&mut res, req_origin.as_deref());
        }
        Ok(res)
    }

    fn authorize_protected_request(
        &self,
        headers: &http::HeaderMap,
    ) -> std::result::Result<(), (StatusCode, &'static str)> {
        if let Some(origin) = headers
            .get(http::header::ORIGIN)
            .and_then(|v| v.to_str().ok())
        {
            if !is_allowed_origin(origin) {
                return Err((StatusCode::FORBIDDEN, "Forbidden origin"));
            }
        }
        let provided = headers
            .get("x-lia-session-token")
            .and_then(|v| v.to_str().ok())
            .or_else(|| {
                headers
                    .get(http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.strip_prefix("Bearer "))
            });
        match provided {
            Some(tok) if constant_time_eq(tok.as_bytes(), self.session_token.as_bytes()) => Ok(()),
            _ => Err((
                StatusCode::UNAUTHORIZED,
                "Unauthorized: valid session token required",
            )),
        }
    }

    fn root_redirect(&self) -> Result<AppResponse> {
        let res = Response::builder()
            .header(hyper::header::LOCATION, "/playground")
            .body(Full::new(Bytes::new()).boxed())?;
        Ok(res)
    }

    fn playground_page(&self) -> Result<AppResponse> {
        let html = inject_playground_session_token(
            &String::from_utf8_lossy(PLAYGROUND_HTML),
            &self.session_token,
        );
        let mut res = Response::builder()
            .header("Content-Type", "text/html; charset=utf-8")
            .body(Full::new(Bytes::from(html)).boxed())?;
        set_security_headers(&mut res);
        Ok(res)
    }

    fn arena_page(&self) -> Result<AppResponse> {
        let res = Response::builder()
            .header("Content-Type", "text/html; charset=utf-8")
            .body(Full::new(Bytes::from(ARENA_HTML)).boxed())?;
        Ok(res)
    }

    fn list_models(&self) -> Result<AppResponse> {
        let data = json!({ "data": self.models });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    fn list_roles(&self) -> Result<AppResponse> {
        let data = json!({ "data": self.roles });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    fn list_rags(&self) -> Result<AppResponse> {
        let data = json!({ "data": self.rags });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    fn validate_session_name(raw: &str) -> Result<String> {
        let decoded = urlencoding::decode(raw)
            .map_err(|_| anyhow!("Invalid session name encoding"))?
            .into_owned();
        let name = decoded.trim();
        if name.is_empty()
            || name.len() > 128
            || name == "."
            || name == ".."
            || name.contains('/')
            || name.contains('\\')
            || name.contains("..")
            || name.chars().any(|c| c.is_control())
        {
            bail!("Invalid session name '{name}'");
        }
        Ok(name.to_string())
    }

    fn list_sessions_api(&self) -> Result<AppResponse> {
        let names = self.config.list_sessions();
        let mut items = Vec::new();
        for name in names {
            let path = self.config.session_file(&name);
            let updated_at = std::fs::metadata(&path)
                .ok()
                .and_then(|m| m.modified().ok())
                .map(|t| chrono::DateTime::<Utc>::from(t).to_rfc3339());
            let (model, message_count, compressed_count, local_only, cognitive_mode, rag, title) =
                match Session::load(&self.config, &name, &path) {
                    Ok(session) => {
                        let first_user = session
                            .messages()
                            .iter()
                            .find(|m| m.role.is_user())
                            .map(|m| m.content.to_text())
                            .unwrap_or_default();
                        let title = if first_user.trim().is_empty() {
                            name.clone()
                        } else {
                            let s: String = first_user.trim().chars().take(60).collect();
                            format!("{name} — {s}")
                        };
                        (
                            session.model_id().to_string(),
                            session.messages().len(),
                            session.compressed_messages().len(),
                            session.local_only(),
                            session.cognitive_mode().map(|s| s.to_string()),
                            session.rag().map(|s| s.to_string()),
                            title,
                        )
                    }
                    Err(_) => (String::new(), 0, 0, false, None, None, name.clone()),
                };
            items.push(json!({
                "id": name,
                "name": name,
                "title": title,
                "model": model,
                "message_count": message_count,
                "compressed_count": compressed_count,
                "local_only": local_only,
                "cognitive_mode": cognitive_mode,
                "rag": rag,
                "updated_at": updated_at,
            }));
        }
        items.sort_by(|a, b| {
            let ta = a["updated_at"].as_str().unwrap_or("");
            let tb = b["updated_at"].as_str().unwrap_or("");
            tb.cmp(ta)
        });
        let data = json!({
            "data": items,
            "compress_threshold": self.config.compress_threshold,
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    fn get_session_api(&self, raw_name: &str, status: &mut StatusCode) -> Result<AppResponse> {
        let name = Self::validate_session_name(raw_name)?;
        let path = self.config.session_file(&name);
        if !path.is_file() {
            *status = StatusCode::NOT_FOUND;
            bail!("Session '{name}' not found");
        }
        let version = session_version(&path).unwrap_or_default();
        let session = Session::load(&self.config, &name, &path)?;
        let data = json!({
            "id": name,
            "name": name,
            "version": version,
            "model": session.model_id(),
            "temperature": session.temperature(),
            "top_p": session.top_p(),
            "role": session.role_name(),
            "local_only": session.local_only(),
            "cognitive_mode": session.cognitive_mode(),
            "rag": session.rag(),
            "tokens": session.tokens(),
            "compress_threshold": self.config.compress_threshold,
            "compressed_count": session.compressed_messages().len(),
            "messages": session.messages(),
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .header("ETag", format!("\"{version}\""))
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn put_session_api(
        &self,
        raw_name: &str,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let name = Self::validate_session_name(raw_name)?;
        let if_match = req
            .headers()
            .get(http::header::IF_MATCH)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().trim_matches('"').to_string());
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid session json, {err}"))?;

        let expected_version = body["expected_version"]
            .as_str()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or(if_match);

        let raw_messages = body["messages"].as_array().cloned().unwrap_or_default();
        let messages = parse_messages(raw_messages)?;
        let model_id = body["model"].as_str().map(|s| {
            if s.trim() == DEFAULT_MODEL_NAME {
                self.config.model.id()
            } else {
                s.to_string()
            }
        });
        let temperature = body["temperature"].as_f64();
        let top_p = body["top_p"].as_f64();
        let role_name = body["role"].as_str().map(|s| s.to_string());
        let local_only = body["local_only"].as_bool();
        let cognitive_mode = match body["cognitive_mode"].as_str() {
            Some(raw) if !raw.trim().is_empty() => {
                let parsed = raw
                    .trim()
                    .parse::<crate::federation::CognitiveMode>()
                    .map_err(|err| anyhow!("Invalid cognitive_mode: {err}"))?;
                Some(parsed.as_str().to_string())
            }
            Some(_) => Some(String::new()),
            None => None,
        };
        let rag = body["rag"].as_str().map(|s| s.to_string());

        let path = self.config.session_file(&name);
        let _lock = SessionFileLock::acquire(&path)?;

        if path.is_file() {
            let current_version = session_version(&path).unwrap_or_default();
            if let Some(exp) = expected_version.as_deref() {
                if exp != current_version {
                    *status = StatusCode::CONFLICT;
                    let conflict = json!({
                        "error": "conflict",
                        "message": "Session was modified concurrently; reload before saving",
                        "current_version": current_version,
                    });
                    let res = Response::builder()
                        .header("Content-Type", "application/json; charset=utf-8")
                        .body(Full::new(Bytes::from(conflict.to_string())).boxed())?;
                    return Ok(res);
                }
            }
        }

        let mut session = if path.is_file() {
            Session::load(&self.config, &name, &path)
                .unwrap_or_else(|_| Session::new(&self.config, &name))
        } else {
            Session::new(&self.config, &name)
        };
        session.update_from_api(
            model_id,
            temperature,
            top_p,
            role_name,
            local_only,
            cognitive_mode,
            rag,
            messages,
        );
        session.save(&name, &path, false)?;

        let new_version = session_version(&path).unwrap_or_default();
        let needs_compress = session.need_compress(self.config.compress_threshold);
        let data = json!({
            "id": name,
            "name": name,
            "saved": true,
            "version": new_version,
            "tokens": session.tokens(),
            "needs_compress": needs_compress,
            "local_only": session.local_only(),
            "cognitive_mode": session.cognitive_mode(),
            "rag": session.rag(),
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .header("ETag", format!("\"{new_version}\""))
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    fn delete_session_api(
        &self,
        raw_name: &str,
        headers: &http::HeaderMap,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let confirmed = headers
            .get("x-lia-confirm-delete")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        if !confirmed {
            *status = StatusCode::PRECONDITION_REQUIRED;
            bail!("Explicit confirmation header 'X-LIA-Confirm-Delete: true' is required");
        }
        let name = Self::validate_session_name(raw_name)?;
        let path = self.config.session_file(&name);
        let _lock = SessionFileLock::acquire(&path)?;
        if path.is_file() {
            std::fs::remove_file(&path)?;
            info!("AUDIT session_delete name={name} status=deleted");
        } else {
            info!("AUDIT session_delete name={name} status=not_found");
        }
        let data = json!({ "id": name, "deleted": true });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn compress_session_api(&self, raw_name: &str) -> Result<AppResponse> {
        let name = Self::validate_session_name(raw_name)?;
        let path = self.config.session_file(&name);
        if !path.is_file() {
            bail!("Session '{name}' not found");
        }
        let _lock = SessionFileLock::acquire(&path)?;
        let mut cfg = self.config.clone();
        cfg.use_session(Some(&name))?;
        let global_cfg = Arc::new(RwLock::new(cfg));
        Config::compress_session(&global_cfg).await?;
        let (tokens, compressed_count) = {
            let mut guard = global_cfg.write();
            if let Some(session) = guard.session.as_mut() {
                session.save(&name, &path, false)?;
                (session.tokens(), session.compressed_messages().len())
            } else {
                (0, 0)
            }
        };
        let new_version = session_version(&path).unwrap_or_default();
        let data = json!({
            "id": name,
            "compressed": true,
            "version": new_version,
            "tokens": tokens,
            "compressed_count": compressed_count,
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .header("ETag", format!("\"{new_version}\""))
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn federation_status_api(&self) -> Result<AppResponse> {
        if let Some(cached) = self.perf.cache_get("federation_status") {
            let res = Response::builder()
                .header("Content-Type", "application/json; charset=utf-8")
                .header("X-Lia-Cache", "HIT")
                .body(Full::new(Bytes::from(cached.to_string())).boxed())?;
            return Ok(res);
        }
        let spool_path = self.config.spool_file();
        let pending_spool = std::fs::read_to_string(&spool_path)
            .map(|c| c.lines().filter(|l| !l.trim().is_empty()).count())
            .unwrap_or(0);
        let (online, base_url, circuit_open) = if !self.perf.allow_federated_call() {
            (
                false,
                self.config
                    .federation_client()
                    .map(|f| f.base_url().to_string())
                    .unwrap_or_default(),
                true,
            )
        } else {
            match self.config.federation_client() {
                Ok(fed) => {
                    let ok = fed.health_check().await;
                    if ok {
                        self.perf.record_federated_success();
                    } else {
                        self.perf.record_federated_failure();
                    }
                    (ok, fed.base_url().to_string(), false)
                }
                Err(_) => (false, String::new(), false),
            }
        };
        let ct112_state = if circuit_open {
            "DEGRADED"
        } else if online {
            "ONLINE"
        } else if base_url.is_empty() {
            "NOT_CONFIGURED"
        } else {
            "OFFLINE"
        };
        let hermes_url = std::env::var("LIA_HERMES_URL")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let hermes_state = match hermes_url.as_deref() {
            Some(url) => {
                let probe_url = format!("{}/health", url.trim_end_matches('/'));
                match reqwest::Client::builder()
                    .timeout(std::time::Duration::from_millis(1200))
                    .no_proxy()
                    .build()
                {
                    Ok(c) => match c.get(&probe_url).send().await {
                        Ok(r) if r.status().is_success() => "ONLINE",
                        Ok(r)
                            if r.status() == reqwest::StatusCode::UNAUTHORIZED
                                || r.status() == reqwest::StatusCode::FORBIDDEN =>
                        {
                            "UNAUTHORIZED"
                        }
                        _ => "OFFLINE",
                    },
                    Err(_) => "OFFLINE",
                }
            }
            None => "NOT_CONFIGURED",
        };
        let mcp_configured = std::env::var("LIA_MCP_HUB_CMD")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .is_some()
            || std::env::var("LIA_MCP_HUB_URL")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .is_some();
        let mcp_state = if mcp_configured {
            "NOT_CHECKED"
        } else {
            "NOT_CONFIGURED"
        };
        let data = json!({
            "online": online,
            "state": ct112_state,
            "systemone_url": base_url,
            "default_mode": self.config.cognitive_mode().as_str(),
            "auto_ingest": self.config.federation_auto_ingest,
            "pending_spool": pending_spool,
            "circuit_open": circuit_open,
            "authorities": {
                "ct112_systemone": ct112_state,
                "ct113_graphiti": if online { "ONLINE" } else { ct112_state },
                "ct114_research": if online { "ONLINE" } else { ct112_state },
                "ct201_hermes": hermes_state,
                "ct202_knowledge_vault": if online { "ONLINE" } else { ct112_state },
                "ct220_mcp_hub": mcp_state,
            }
        });
        self.perf.cache_set(
            "federation_status",
            data.clone(),
            std::time::Duration::from_secs(crate::perf::CACHE_TTL_FEDERATION_STATUS_SECS),
        );
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .header("X-Lia-Cache", "MISS")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn federation_context_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let Some(_permit) = self
            .perf
            .try_acquire_permit(crate::perf::ExecutionPath::Cognitive)
        else {
            *status = StatusCode::TOO_MANY_REQUESTS;
            bail!("BACKPRESSURE_LIMIT: cognitive context concurrency limit reached");
        };
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid federation request json, {err}"))?;
        let local_only = body["local_only"].as_bool().unwrap_or(false);
        if local_only {
            let data = json!({
                "mode": "local",
                "context": "",
                "sources": [],
                "status": { "state": "local-only", "detail": "Session marked local-only; federation blocked" },
            });
            let res = Response::builder()
                .header("Content-Type", "application/json; charset=utf-8")
                .body(Full::new(Bytes::from(data.to_string())).boxed())?;
            return Ok(res);
        }
        let mode_str = body["mode"].as_str().unwrap_or("hybrid");
        let query = body["query"].as_str().unwrap_or("");
        let model_id = body["model"].as_str().unwrap_or(DEFAULT_MODEL_NAME);
        let history_tokens_used = body["history_tokens_used"].as_u64().unwrap_or(0) as usize;
        let requested_max_output = body["max_output_tokens"].as_u64().map(|v| v as usize);
        let profile_id = body["profile_id"]
            .as_str()
            .or(self.config.federation_profile.as_deref());
        let namespace = body["namespace"]
            .as_str()
            .or(self.config.federation_namespace.as_deref());
        let scope = body["scope"]
            .as_str()
            .map(|s| s.parse::<crate::federation::MemoryScope>())
            .transpose()?
            .unwrap_or(crate::federation::MemoryScope::Collective);

        let mode = mode_str.parse::<crate::federation::CognitiveMode>()?;
        let active_model = if model_id == DEFAULT_MODEL_NAME {
            Some(self.config.model.clone())
        } else {
            Model::retrieve_model(&self.config, model_id, ModelType::Chat)
                .ok()
                .or_else(|| Some(self.config.model.clone()))
        };
        let max_input_tokens = active_model.as_ref().and_then(|m| m.max_input_tokens());
        let max_output_tokens = requested_max_output.or_else(|| {
            active_model
                .as_ref()
                .and_then(|m| m.max_output_tokens())
                .and_then(|v| usize::try_from(v).ok())
        });
        let budget = crate::federation::TokenBudget::compute(
            max_input_tokens,
            max_output_tokens,
            history_tokens_used,
        );
        let identity = crate::federation::FederationIdentity::from_config(profile_id, namespace);
        let fed = self.config.federation_client()?;
        let result = fed
            .fetch_context_with_identity(mode, query, &budget, &identity, scope)
            .await;
        let data = json!({
            "mode": mode.as_str(),
            "scope": scope.as_str(),
            "profile_id": identity.profile_id,
            "namespace": identity.namespace,
            "context": result.text,
            "sources": result.sources,
            "status": result.status,
            "budget": {
                "context_window": budget.context_window,
                "output_reserve_tokens": budget.output_reserve_tokens,
                "history_tokens": budget.history_tokens,
                "local_rag_tokens": budget.local_rag_tokens,
                "federated_context_tokens": budget.federated_context_tokens,
            }
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn federation_memorize_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid memorize json, {err}"))?;
        let local_only = body["local_only"].as_bool().unwrap_or(false);
        let scope = body["scope"]
            .as_str()
            .unwrap_or("collective")
            .parse::<crate::federation::MemoryScope>()?;
        if local_only || scope == crate::federation::MemoryScope::PrivateLocal {
            *status = StatusCode::FORBIDDEN;
            let blocked = json!({
                "outcome": "blocked_local_only",
                "error": "LOCAL_ONLY_BLOCKED",
                "message": "Private/local-only sessions are strictly forbidden from federated ingestion",
            });
            let res = Response::builder()
                .header("Content-Type", "application/json; charset=utf-8")
                .body(Full::new(Bytes::from(blocked.to_string())).boxed())?;
            return Ok(res);
        }
        let fact = body["text"]
            .as_str()
            .or_else(|| body["fact"].as_str())
            .unwrap_or("");
        let kind = body["kind"].as_str().unwrap_or("fact");
        let session_name = body["session"].as_str().unwrap_or("web");
        let profile_id = body["profile_id"]
            .as_str()
            .or(self.config.federation_profile.as_deref());
        let namespace = body["namespace"]
            .as_str()
            .or(self.config.federation_namespace.as_deref());
        let identity = crate::federation::FederationIdentity::from_config(profile_id, namespace);
        let fed = self.config.federation_client()?;
        let spool_path = self.config.spool_file();
        let (outcome, idempotency_key) = fed
            .memorize_fact(
                &spool_path,
                crate::federation::MemorizeRequest {
                    session_name,
                    fact,
                    kind,
                    scope,
                    local_only,
                    identity: &identity,
                },
            )
            .await;
        let outcome_str = match outcome {
            crate::federation::IngestOutcome::Sent => "sent",
            crate::federation::IngestOutcome::Spooled => "spooled",
            crate::federation::IngestOutcome::Denied => {
                *status = StatusCode::FORBIDDEN;
                "denied"
            }
            crate::federation::IngestOutcome::BlockedLocalOnly => {
                *status = StatusCode::FORBIDDEN;
                "blocked_local_only"
            }
            crate::federation::IngestOutcome::Skipped => "skipped",
        };
        let data = json!({
            "outcome": outcome_str,
            "idempotency_key": idempotency_key,
            "scope": scope.as_str(),
            "profile_id": identity.profile_id,
            "namespace": identity.namespace,
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn federation_revoke_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid revoke json, {err}"))?;
        let key = body["idempotency_key"].as_str().unwrap_or("");
        let reason = body["reason"].as_str().unwrap_or("revoked_by_user");
        let scope = body["scope"]
            .as_str()
            .unwrap_or("collective")
            .parse::<crate::federation::MemoryScope>()?;
        let profile_id = body["profile_id"]
            .as_str()
            .or(self.config.federation_profile.as_deref());
        let namespace = body["namespace"]
            .as_str()
            .or(self.config.federation_namespace.as_deref());
        let identity = crate::federation::FederationIdentity::from_config(profile_id, namespace);
        let fed = self.config.federation_client()?;
        let spool_path = self.config.spool_file();
        let report = fed
            .revoke_fact_with_reconciliation(&spool_path, key, reason, scope, &identity)
            .await;
        let outcome_str = match report.outcome {
            crate::federation::RevokeOutcome::Revoked => "revoked",
            crate::federation::RevokeOutcome::Spooled => "spooled",
            crate::federation::RevokeOutcome::Denied => {
                *status = StatusCode::FORBIDDEN;
                "denied"
            }
            crate::federation::RevokeOutcome::UnsupportedByAuthority => {
                *status = StatusCode::NOT_IMPLEMENTED;
                "unsupported_by_authority"
            }
        };
        info!(
            "AUDIT federation_revoke key={} outcome={} tombstone={} spool_purged={}",
            key, outcome_str, report.local_tombstone_recorded, report.spool_purged
        );
        let data = json!({
            "outcome": outcome_str,
            "audit_id": report.audit_id,
            "idempotency_key": report.idempotency_key,
            "authority": report.authority,
            "reconciled_authorities": report.reconciled_authorities,
            "local_tombstone_recorded": report.local_tombstone_recorded,
            "spool_purged": report.spool_purged,
            "scope": scope.as_str(),
            "profile_id": identity.profile_id,
            "namespace": identity.namespace,
            "timestamp": report.timestamp,
            "detail": report.detail,
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn federation_sync_api(&self) -> Result<AppResponse> {
        if let Some(reason) = self
            .perf
            .should_suspend_background(self.resources.current_state())
        {
            let data = json!({
                "drained": 0,
                "suspended": true,
                "reason": reason,
                "persistence_state": "deferred_for_priority_workload",
            });
            let res = Response::builder()
                .header("Content-Type", "application/json; charset=utf-8")
                .body(Full::new(Bytes::from(data.to_string())).boxed())?;
            return Ok(res);
        }
        let Some(_permit) = self
            .perf
            .try_acquire_permit(crate::perf::ExecutionPath::Background)
        else {
            bail!("BACKPRESSURE_LIMIT: background sync concurrency limit reached");
        };
        let spool_path = self.config.spool_file();
        let identity = crate::federation::FederationIdentity::from_config(
            self.config.federation_profile.as_deref(),
            self.config.federation_namespace.as_deref(),
        );
        let fed = self.config.federation_client()?;
        let drained = fed.drain_spool_with_identity(&spool_path, &identity).await;
        let remaining_spool = std::fs::read_to_string(&spool_path)
            .map(|c| c.lines().filter(|l| !l.trim().is_empty()).count())
            .unwrap_or(0);
        let online = fed.health_check().await;
        let data = json!({
            "drained": drained,
            "remaining_spool": remaining_spool,
            "online": online,
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn search_rag(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let Some(_permit) = self
            .perf
            .try_acquire_permit(crate::perf::ExecutionPath::Cognitive)
        else {
            *status = StatusCode::TOO_MANY_REQUESTS;
            bail!("BACKPRESSURE_LIMIT: cognitive RAG search concurrency limit reached");
        };
        let req_body = collect_limited_body(req, status).await?;
        let req_body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid request json, {err}"))?;

        debug!("search rag request: {req_body}");
        let SearchRagReqBody { name, input } = serde_json::from_value(req_body)
            .map_err(|err| anyhow!("Invalid request body, {err}"))?;

        let config = Arc::new(RwLock::new(self.config.clone()));

        let abort_signal = create_abort_signal();

        let rag_path = config.read().rag_file(&name);
        let rag = Rag::load(&config, &name, &rag_path)?;

        let rag_result = Config::search_rag(&config, &rag, &input, abort_signal).await?;

        let data = json!({ "data": rag_result });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn resources_status_api(&self) -> Result<AppResponse> {
        if let Some(cached) = self.perf.cache_get("resources_status") {
            let res = Response::builder()
                .header("Content-Type", "application/json; charset=utf-8")
                .header("X-Lia-Cache", "HIT")
                .body(Full::new(Bytes::from(cached.to_string())).boxed())?;
            return Ok(res);
        }
        let snap = self.resources.status().await;
        let val = serde_json::to_value(&snap)?;
        self.perf.cache_set(
            "resources_status",
            val.clone(),
            std::time::Duration::from_secs(crate::perf::CACHE_TTL_RESOURCES_STATUS_SECS),
        );
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .header("X-Lia-Cache", "MISS")
            .body(Full::new(Bytes::from(val.to_string())).boxed())?;
        Ok(res)
    }

    async fn resources_release_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = if req_body.is_empty() {
            json!({})
        } else {
            serde_json::from_slice(&req_body)
                .map_err(|err| anyhow!("Invalid resources release json, {err}"))?
        };
        if let Some(idle_secs) = body.get("idle_unload_seconds") {
            let val = idle_secs.as_u64();
            self.resources.set_idle_unload_seconds(val)?;
        }
        let drain_ms = body["drain_timeout_ms"].as_u64().unwrap_or(10_000);
        info!("AUDIT resource_release requested drain_timeout_ms={drain_ms}");
        let snap = self.resources.release_resources(drain_ms).await?;
        self.perf.cache_invalidate("resources_status");
        info!(
            "AUDIT resource_release completed state={} reclaimed_vram_mib={}",
            snap.state, snap.last_reclaimed_vram_mib
        );
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&snap)?)).boxed())?;
        Ok(res)
    }

    async fn resources_reserve_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = if req_body.is_empty() {
            json!({})
        } else {
            serde_json::from_slice(&req_body)
                .map_err(|err| anyhow!("Invalid resources reserve json, {err}"))?
        };
        let owner = body["owner"].as_str().unwrap_or("lia-studio");
        let reason = body["reason"].as_str().unwrap_or("studio_mode");
        let job_id = body["job_id"].as_str().map(|s| s.to_string());
        let drain_ms = body["drain_timeout_ms"].as_u64().unwrap_or(10_000);
        info!("AUDIT resource_reserve owner={owner} reason={reason}");
        let snap = self
            .resources
            .reserve_studio(owner, reason, job_id, drain_ms)
            .await?;
        self.perf.cache_invalidate("resources_status");
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&snap)?)).boxed())?;
        Ok(res)
    }

    async fn resources_resume_api(&self) -> Result<AppResponse> {
        info!("AUDIT resource_resume requested");
        let snap = self.resources.resume_ai().await?;
        self.perf.cache_invalidate("resources_status");
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&snap)?)).boxed())?;
        Ok(res)
    }

    async fn resources_events_api(&self) -> Result<AppResponse> {
        let snap = self.resources.status().await;
        let events = self.resources.recent_events();
        let mut payload = String::new();
        payload.push_str(&format!(
            "event: status\ndata: {}\n\n",
            serde_json::to_string(&snap)?
        ));
        for ev in events {
            payload.push_str(&format!(
                "event: audit\ndata: {}\n\n",
                serde_json::to_string(&ev)?
            ));
        }
        let res = Response::builder()
            .header("Content-Type", "text/event-stream; charset=utf-8")
            .header("Cache-Control", "no-store")
            .body(Full::new(Bytes::from(payload)).boxed())?;
        Ok(res)
    }

    fn record_capability_execution(&self, rec: &crate::federation::CapabilityExecutionRecord) {
        let mut hist = self.capability_history.lock();
        hist.insert(0, rec.clone());
        if hist.len() > 50 {
            hist.truncate(50);
        }
    }

    fn acquire_federated_guard(
        &self,
        op: &str,
        status: &mut StatusCode,
    ) -> Result<tokio::sync::OwnedSemaphorePermit> {
        let Some(permit) = self
            .perf
            .try_acquire_permit(crate::perf::ExecutionPath::Federated)
        else {
            *status = StatusCode::TOO_MANY_REQUESTS;
            bail!("BACKPRESSURE_LIMIT: federated {op} concurrency limit reached");
        };
        if !self.perf.allow_federated_call() {
            *status = StatusCode::SERVICE_UNAVAILABLE;
            bail!("CIRCUIT_OPEN: federation circuit breaker is open for {op}");
        }
        Ok(permit)
    }

    fn admission_blocked_response(
        res_state: crate::resources::ResourceState,
        msg: String,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        *status = StatusCode::SERVICE_UNAVAILABLE;
        let err_body = json!({
            "error": {
                "code": if res_state == crate::resources::ResourceState::StudioReserved {
                    "GPU_STUDIO_RESERVED"
                } else {
                    "GPU_ADMISSION_BLOCKED"
                },
                "state": res_state,
                "message": msg,
            }
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(err_body.to_string())).boxed())?;
        Ok(res)
    }

    async fn capabilities_discover_api(&self, status: &mut StatusCode) -> Result<AppResponse> {
        if let Some(cached) = self.perf.cache_get("capabilities_discover") {
            let res = Response::builder()
                .header("Content-Type", "application/json; charset=utf-8")
                .header("X-Lia-Cache", "HIT")
                .body(Full::new(Bytes::from(cached.to_string())).boxed())?;
            return Ok(res);
        }
        let _permit = self.acquire_federated_guard("discovery", status)?;
        let identity = crate::federation::FederationIdentity::from_config(
            self.config.federation_profile.as_deref(),
            self.config.federation_namespace.as_deref(),
        );
        let fed = self.config.federation_client()?;
        let catalog = fed.discover_capabilities(&identity).await;
        let val = serde_json::to_value(&catalog)?;
        if catalog.online {
            self.perf.record_federated_success();
            self.perf.cache_set(
                "capabilities_discover",
                val.clone(),
                std::time::Duration::from_secs(crate::perf::CACHE_TTL_CAPABILITIES_DISCOVER_SECS),
            );
        } else {
            self.perf.record_federated_failure();
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .header("X-Lia-Cache", "MISS")
            .body(Full::new(Bytes::from(val.to_string())).boxed())?;
        Ok(res)
    }

    fn performance_status_api(&self) -> Result<AppResponse> {
        let data = self.perf.status_snapshot(self.resources.current_state());
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    fn performance_cache_invalidate_api(&self) -> Result<AppResponse> {
        let cleared = self.perf.cache_invalidate_all();
        let data = json!({
            "cleared_entries": cleared,
            "status": "ok",
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn capabilities_execute_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid capability execute json, {err}"))?;
        let skill_id = body["skill"].as_str().unwrap_or("");
        let input = body["input"].as_str().unwrap_or("");
        let args = body.get("args").cloned().unwrap_or_else(|| json!({}));
        let approved_sensitive = body["approved_sensitive"].as_bool().unwrap_or(false);
        let local_only = body["local_only"].as_bool().unwrap_or(false);
        let _permit = if !local_only {
            Some(self.acquire_federated_guard("capability execute", status)?)
        } else {
            None
        };
        let profile_id = body["profile_id"]
            .as_str()
            .or(self.config.federation_profile.as_deref());
        let namespace = body["namespace"]
            .as_str()
            .or(self.config.federation_namespace.as_deref());
        let identity = crate::federation::FederationIdentity::from_config(profile_id, namespace);
        let fed = self.config.federation_client()?;
        info!("AUDIT capability_execute skill={skill_id} local_only={local_only}");
        let rec = fed
            .execute_skill(crate::federation::SkillRunRequest {
                skill_id,
                input,
                args,
                approved_sensitive,
                local_only,
                identity: &identity,
            })
            .await;
        if !local_only {
            if rec.status == "offline" {
                self.perf.record_federated_failure();
            } else {
                self.perf.record_federated_success();
            }
        }
        self.record_capability_execution(&rec);
        if rec.status == "blocked_local_only" || rec.status == "denied" {
            *status = StatusCode::FORBIDDEN;
        } else if rec.status == "approval_required" {
            *status = StatusCode::PRECONDITION_REQUIRED;
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&rec)?)).boxed())?;
        Ok(res)
    }

    async fn capabilities_mcp_tools_api(&self, status: &mut StatusCode) -> Result<AppResponse> {
        if let Some(cached) = self.perf.cache_get("capabilities_mcp_tools") {
            let res = Response::builder()
                .header("Content-Type", "application/json; charset=utf-8")
                .header("X-Lia-Cache", "HIT")
                .body(Full::new(Bytes::from(cached.to_string())).boxed())?;
            return Ok(res);
        }
        let _permit = self.acquire_federated_guard("mcp tools discovery", status)?;
        let identity = crate::federation::FederationIdentity::from_config(
            self.config.federation_profile.as_deref(),
            self.config.federation_namespace.as_deref(),
        );
        let fed = self.config.federation_client()?;
        let mcp = crate::federation::McpHubClient::from_env(fed.base_url(), None);
        let catalog = mcp.discover_tools(&identity).await;
        let val = serde_json::to_value(&catalog)?;
        if catalog.online {
            self.perf.record_federated_success();
            self.perf.cache_set(
                "capabilities_mcp_tools",
                val.clone(),
                std::time::Duration::from_secs(crate::perf::CACHE_TTL_CAPABILITIES_DISCOVER_SECS),
            );
        } else {
            self.perf.record_federated_failure();
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .header("X-Lia-Cache", "MISS")
            .body(Full::new(Bytes::from(val.to_string())).boxed())?;
        Ok(res)
    }

    async fn capabilities_mcp_call_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid MCP call json, {err}"))?;
        let tool_name = body["tool"]
            .as_str()
            .or_else(|| body["name"].as_str())
            .unwrap_or("");
        let arguments = body
            .get("arguments")
            .or_else(|| body.get("args"))
            .cloned()
            .unwrap_or_else(|| json!({}));
        let approved_sensitive = body["approved_sensitive"].as_bool().unwrap_or(false);
        let local_only = body["local_only"].as_bool().unwrap_or(false);
        let _permit = if !local_only {
            Some(self.acquire_federated_guard("mcp tool call", status)?)
        } else {
            None
        };
        let profile_id = body["profile_id"]
            .as_str()
            .or(self.config.federation_profile.as_deref());
        let namespace = body["namespace"]
            .as_str()
            .or(self.config.federation_namespace.as_deref());
        let identity = crate::federation::FederationIdentity::from_config(profile_id, namespace);
        let fed = self.config.federation_client()?;
        let mcp = crate::federation::McpHubClient::from_env(fed.base_url(), None);
        info!("AUDIT mcp_tool_call tool={tool_name} local_only={local_only}");
        let rec = mcp
            .call_tool(crate::federation::McpCallRequest {
                tool_name,
                arguments,
                approved_sensitive,
                local_only,
                identity: &identity,
            })
            .await;
        if !local_only {
            if rec.status == "offline" {
                self.perf.record_federated_failure();
            } else {
                self.perf.record_federated_success();
            }
        }
        self.record_capability_execution(&rec);
        if rec.status == "blocked_local_only" || rec.status == "denied" {
            *status = StatusCode::FORBIDDEN;
        } else if rec.status == "approval_required" {
            *status = StatusCode::PRECONDITION_REQUIRED;
        } else if rec.status == "offline" {
            *status = StatusCode::SERVICE_UNAVAILABLE;
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&rec)?)).boxed())?;
        Ok(res)
    }

    async fn capabilities_jobs_submit_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid Hermes job submit json, {err}"))?;
        let local_only = body["local_only"].as_bool().unwrap_or(false);
        let _permit = if !local_only {
            Some(self.acquire_federated_guard("hermes job submit", status)?)
        } else {
            None
        };
        let profile_id = body["profile_id"]
            .as_str()
            .or(self.config.federation_profile.as_deref());
        let namespace = body["namespace"]
            .as_str()
            .or(self.config.federation_namespace.as_deref());
        let identity = crate::federation::FederationIdentity::from_config(profile_id, namespace);
        let submit_req = crate::federation::HermesJobSubmitRequest {
            prompt: body["prompt"]
                .as_str()
                .or_else(|| body["input"].as_str())
                .unwrap_or("")
                .to_string(),
            model: body["model"].as_str().map(|s| s.to_string()),
            profile: body["profile"].as_str().map(|s| s.to_string()),
            idempotency_key: body["idempotency_key"].as_str().map(|s| s.to_string()),
            metadata: body.get("metadata").cloned().unwrap_or_else(|| json!({})),
        };
        let hermes = crate::federation::HermesRunsClient::from_env(None);
        info!("AUDIT hermes_job_submit local_only={local_only}");
        let job = hermes.submit_job(&submit_req, &identity, local_only).await;
        if !local_only {
            if job.status == "offline" {
                self.perf.record_federated_failure();
            } else {
                self.perf.record_federated_success();
            }
        }
        self.record_capability_execution(&crate::federation::CapabilityExecutionRecord {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: job.timestamp.clone(),
            kind: "hermes_job_submit".into(),
            target: if job.run_id.is_empty() {
                "CT201:/v1/runs".into()
            } else {
                job.run_id.clone()
            },
            service: "CT201".into(),
            profile_id: identity.profile_id.clone(),
            status: job.status.clone(),
            duration_ms: job.duration_ms,
            result: serde_json::to_value(&job).unwrap_or_else(|_| json!({})),
        });
        match job.status.as_str() {
            "blocked_local_only" | "denied" => *status = StatusCode::FORBIDDEN,
            "offline" => *status = StatusCode::SERVICE_UNAVAILABLE,
            "queued" | "running" => *status = StatusCode::ACCEPTED,
            _ => {}
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&job)?)).boxed())?;
        Ok(res)
    }

    async fn capabilities_jobs_status_api(
        &self,
        run_id: &str,
        profile: Option<&str>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let _permit = self.acquire_federated_guard("hermes job status", status)?;
        let identity = crate::federation::FederationIdentity::from_config(
            self.config.federation_profile.as_deref(),
            self.config.federation_namespace.as_deref(),
        );
        let hermes = crate::federation::HermesRunsClient::from_env(None);
        let job = hermes
            .get_job_status(run_id, profile, &identity, false)
            .await;
        if job.status == "offline" {
            self.perf.record_federated_failure();
            *status = StatusCode::SERVICE_UNAVAILABLE;
        } else {
            self.perf.record_federated_success();
            if job.status == "denied" {
                *status = StatusCode::FORBIDDEN;
            }
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&job)?)).boxed())?;
        Ok(res)
    }

    async fn capabilities_jobs_cancel_api(
        &self,
        run_id: &str,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = if req_body.is_empty() {
            json!({})
        } else {
            serde_json::from_slice(&req_body)
                .map_err(|err| anyhow!("Invalid Hermes cancel json, {err}"))?
        };
        let local_only = body["local_only"].as_bool().unwrap_or(false);
        let profile = body["profile"].as_str();
        let _permit = if !local_only {
            Some(self.acquire_federated_guard("hermes job cancel", status)?)
        } else {
            None
        };
        let identity = crate::federation::FederationIdentity::from_config(
            self.config.federation_profile.as_deref(),
            self.config.federation_namespace.as_deref(),
        );
        let hermes = crate::federation::HermesRunsClient::from_env(None);
        info!("AUDIT hermes_job_cancel run_id={run_id}");
        let job = hermes
            .cancel_job(run_id, profile, &identity, local_only)
            .await;
        if !local_only {
            if job.status == "offline" {
                self.perf.record_federated_failure();
                *status = StatusCode::SERVICE_UNAVAILABLE;
            } else {
                self.perf.record_federated_success();
            }
        }
        if job.status == "blocked_local_only" || job.status == "denied" {
            *status = StatusCode::FORBIDDEN;
        }
        self.record_capability_execution(&crate::federation::CapabilityExecutionRecord {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: job.timestamp.clone(),
            kind: "hermes_job_cancel".into(),
            target: run_id.to_string(),
            service: "CT201".into(),
            profile_id: identity.profile_id.clone(),
            status: job.status.clone(),
            duration_ms: job.duration_ms,
            result: serde_json::to_value(&job).unwrap_or_else(|_| json!({})),
        });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&job)?)).boxed())?;
        Ok(res)
    }

    async fn capabilities_jobs_artifact_api(
        &self,
        artifact_id: &str,
        profile: Option<&str>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let _permit = self.acquire_federated_guard("hermes job artifact", status)?;
        let identity = crate::federation::FederationIdentity::from_config(
            self.config.federation_profile.as_deref(),
            self.config.federation_namespace.as_deref(),
        );
        let hermes = crate::federation::HermesRunsClient::from_env(None);
        let art = hermes
            .fetch_artifact(artifact_id, profile, &identity, false)
            .await;
        match art.status.as_str() {
            "offline" => {
                self.perf.record_federated_failure();
                *status = StatusCode::SERVICE_UNAVAILABLE;
            }
            "denied" => {
                self.perf.record_federated_success();
                *status = StatusCode::FORBIDDEN;
            }
            _ => {
                self.perf.record_federated_success();
            }
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&art)?)).boxed())?;
        Ok(res)
    }

    async fn knowledge_revalidate_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let reval_req: crate::knowledge::RevalidationRequest = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid knowledge revalidate json, {err}"))?;
        let is_local_only =
            reval_req.local_only || reval_req.scope == crate::federation::MemoryScope::PrivateLocal;
        let _permit = if !is_local_only {
            Some(self.acquire_federated_guard("knowledge revalidate", status)?)
        } else {
            None
        };
        let identity = crate::federation::FederationIdentity::from_config(
            self.config.federation_profile.as_deref(),
            self.config.federation_namespace.as_deref(),
        );
        let fed = self.config.federation_client()?;
        let kc = crate::knowledge::KnowledgeLifecycleClient::from_federation(&fed);
        info!("AUDIT knowledge_revalidate query={}", reval_req.query);
        let result = kc.revalidate_knowledge(&reval_req, &identity).await;
        if !is_local_only {
            if result.status == "offline" {
                self.perf.record_federated_failure();
            } else {
                self.perf.record_federated_success();
            }
        }
        if result.status == "blocked_local_only" || result.status == "access_denied" {
            *status = StatusCode::FORBIDDEN;
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&result)?)).boxed())?;
        Ok(res)
    }

    async fn capabilities_a2a_validate_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid A2A validate json, {err}"))?;
        let local_only = body["local_only"].as_bool().unwrap_or(false);
        if local_only {
            *status = StatusCode::FORBIDDEN;
            let blocked = json!({
                "status": "blocked_local_only",
                "error": "LOCAL_ONLY_BLOCKED",
                "message": "Private/local-only sessions are strictly forbidden from federated A2A validation",
            });
            let res = Response::builder()
                .header("Content-Type", "application/json; charset=utf-8")
                .body(Full::new(Bytes::from(blocked.to_string())).boxed())?;
            return Ok(res);
        }
        let _permit = self.acquire_federated_guard("a2a validate", status)?;
        let identity = crate::federation::FederationIdentity::from_config(
            self.config.federation_profile.as_deref(),
            self.config.federation_namespace.as_deref(),
        );
        let fed = self.config.federation_client()?;
        let rec = fed.validate_a2a_protocol(body, &identity).await;
        if rec.status == "offline" {
            self.perf.record_federated_failure();
        } else {
            self.perf.record_federated_success();
        }
        self.record_capability_execution(&rec);
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&rec)?)).boxed())?;
        Ok(res)
    }

    fn capabilities_history_api(&self) -> Result<AppResponse> {
        let hist = self.capability_history.lock().clone();
        let data = json!({ "data": hist });
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(data.to_string())).boxed())?;
        Ok(res)
    }

    async fn knowledge_query_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid knowledge query json, {err}"))?;
        let query = body["query"].as_str().unwrap_or("");
        let allow_research = body["allow_research"].as_bool().unwrap_or(true);
        let local_only = body["local_only"].as_bool().unwrap_or(false);
        let scope = body["scope"]
            .as_str()
            .unwrap_or("collective")
            .parse::<crate::federation::MemoryScope>()?;
        let is_local_only = local_only || scope == crate::federation::MemoryScope::PrivateLocal;
        let _permit = if !is_local_only {
            Some(self.acquire_federated_guard("knowledge query", status)?)
        } else {
            None
        };
        let profile_id = body["profile_id"]
            .as_str()
            .or(self.config.federation_profile.as_deref());
        let namespace = body["namespace"]
            .as_str()
            .or(self.config.federation_namespace.as_deref());
        let identity = crate::federation::FederationIdentity::from_config(profile_id, namespace);
        let fed = self.config.federation_client()?;
        let kc = crate::knowledge::KnowledgeLifecycleClient::from_federation(&fed);
        info!("AUDIT knowledge_query allow_research={allow_research} local_only={local_only}");
        let result = kc
            .retrieval_first_query(query, allow_research, local_only, &identity, scope)
            .await;
        if !is_local_only {
            if result.status == "offline" {
                self.perf.record_federated_failure();
            } else {
                self.perf.record_federated_success();
            }
        }
        if result.status == "blocked_local_only" || result.status == "access_denied" {
            *status = StatusCode::FORBIDDEN;
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&result)?)).boxed())?;
        Ok(res)
    }

    async fn knowledge_curation_api(&self, status: &mut StatusCode) -> Result<AppResponse> {
        let _permit = self.acquire_federated_guard("knowledge curation", status)?;
        let identity = crate::federation::FederationIdentity::from_config(
            self.config.federation_profile.as_deref(),
            self.config.federation_namespace.as_deref(),
        );
        let fed = self.config.federation_client()?;
        let kc = crate::knowledge::KnowledgeLifecycleClient::from_federation(&fed);
        let queue = kc.fetch_curation_queue(&identity).await;
        if queue["online"].as_bool() == Some(true) {
            self.perf.record_federated_success();
        } else {
            self.perf.record_federated_failure();
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(queue.to_string())).boxed())?;
        Ok(res)
    }

    async fn knowledge_curate_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let candidate: crate::knowledge::CuratedCandidateInput = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid curate candidate json, {err}"))?;
        let is_local_only =
            candidate.local_only || candidate.scope == crate::federation::MemoryScope::PrivateLocal;
        let _permit = if !is_local_only {
            Some(self.acquire_federated_guard("knowledge curate", status)?)
        } else {
            None
        };
        let identity = crate::federation::FederationIdentity::from_config(
            self.config.federation_profile.as_deref(),
            self.config.federation_namespace.as_deref(),
        );
        let fed = self.config.federation_client()?;
        let kc = crate::knowledge::KnowledgeLifecycleClient::from_federation(&fed);
        info!("AUDIT knowledge_curate title={}", candidate.title);
        let decision = kc
            .evaluate_and_optionally_promote(&candidate, &identity)
            .await;
        if !is_local_only && decision.promoted {
            self.perf.record_federated_success();
        }
        if is_local_only {
            *status = StatusCode::FORBIDDEN;
        }
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&decision)?)).boxed())?;
        Ok(res)
    }

    async fn knowledge_cleanup_dry_run_api(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let req_body = collect_limited_body(req, status).await?;
        let body: Value = if req_body.is_empty() {
            json!({ "candidates": [] })
        } else {
            serde_json::from_slice(&req_body)
                .map_err(|err| anyhow!("Invalid cleanup dry-run json, {err}"))?
        };
        let candidates: Vec<crate::knowledge::CleanupCandidateInput> = body
            .get("candidates")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|err| anyhow!("Invalid cleanup candidates, {err}"))?
            .unwrap_or_default();
        info!("AUDIT knowledge_cleanup_dry_run count={}", candidates.len());
        let plan = crate::knowledge::build_governed_cleanup_plan(&candidates);
        let res = Response::builder()
            .header("Content-Type", "application/json; charset=utf-8")
            .body(Full::new(Bytes::from(serde_json::to_string(&plan)?)).boxed())?;
        Ok(res)
    }

    async fn chat_completions(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let admission = match self.resources.try_admit_inference() {
            Ok(guard) => guard,
            Err((res_state, msg)) => {
                return Self::admission_blocked_response(res_state, msg, status);
            }
        };
        let fast_path_guard = self.perf.enter_fast_path_inference();
        let req_body = collect_limited_body(req, status).await?;
        let req_body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid request json, {err}"))?;

        debug!("chat completions request: {req_body}");
        let req_body = serde_json::from_value(req_body)
            .map_err(|err| anyhow!("Invalid request body, {err}"))?;

        let ChatCompletionsReqBody {
            model,
            messages,
            temperature,
            top_p,
            max_tokens,
            stream,
            tools,
        } = req_body;

        let mut messages =
            parse_messages(messages).map_err(|err| anyhow!("Invalid request body, {err}"))?;

        let functions = parse_tools(tools).map_err(|err| anyhow!("Invalid request body, {err}"))?;

        let config = self.config.clone();

        let default_model = config.model.clone();

        let config = Arc::new(RwLock::new(config));

        let (model_name, change) = if model == DEFAULT_MODEL_NAME {
            (default_model.id(), true)
        } else if default_model.id() == model {
            (model, false)
        } else {
            (model, true)
        };

        if change {
            config.write().set_model(&model_name)?;
        }

        let mut client = init_client(&config, None)?;
        if max_tokens.is_some() {
            client.model_mut().set_max_tokens(max_tokens, true);
        }
        let abort_signal = create_abort_signal();
        let http_client = client.build_client()?;

        let completion_id = generate_completion_id();
        let created = Utc::now().timestamp();

        patch_messages(&mut messages, client.model());

        let data: ChatCompletionsData = ChatCompletionsData {
            messages,
            temperature,
            top_p,
            functions,
            stream,
        };

        if stream {
            let (tx, mut rx) = unbounded_channel();
            tokio::spawn(async move {
                let _admission = admission;
                let _fast_path_guard = fast_path_guard;
                let is_first = Arc::new(AtomicBool::new(true));
                let (sse_tx, sse_rx) = unbounded_channel();
                let mut handler = SseHandler::new(sse_tx, abort_signal.clone());
                async fn map_event(
                    mut sse_rx: UnboundedReceiver<SseEvent>,
                    tx: &UnboundedSender<ResEvent>,
                    is_first: Arc<AtomicBool>,
                    abort_signal: AbortSignal,
                ) {
                    while let Some(reply_event) = sse_rx.recv().await {
                        if is_first.load(Ordering::SeqCst) {
                            if tx.send(ResEvent::First(None)).is_err() {
                                abort_signal.set_ctrlc();
                                sse_rx.close();
                                break;
                            }
                            is_first.store(false, Ordering::SeqCst);
                        }
                        match reply_event {
                            SseEvent::Text(text) => {
                                if tx.send(ResEvent::Text(text)).is_err() {
                                    abort_signal.set_ctrlc();
                                    sse_rx.close();
                                    break;
                                }
                            }
                            SseEvent::Done => {
                                if tx.send(ResEvent::Done).is_err() {
                                    abort_signal.set_ctrlc();
                                }
                                sse_rx.close();
                                break;
                            }
                        }
                    }
                }
                async fn chat_completions(
                    client: &dyn Client,
                    http_client: &reqwest::Client,
                    handler: &mut SseHandler,
                    mut data: ChatCompletionsData,
                    tx: &UnboundedSender<ResEvent>,
                    is_first: Arc<AtomicBool>,
                ) {
                    if client.model().no_stream() {
                        data.stream = false;
                        let ret = client.chat_completions_inner(http_client, data).await;
                        match ret {
                            Ok(output) => {
                                let ChatCompletionsOutput {
                                    text, tool_calls, ..
                                } = output;
                                let _ = tx.send(ResEvent::First(None));
                                is_first.store(false, Ordering::SeqCst);
                                let _ = tx.send(ResEvent::Text(text));
                                if !tool_calls.is_empty() {
                                    let _ = tx.send(ResEvent::ToolCalls(tool_calls));
                                }
                            }
                            Err(err) => {
                                let _ = tx.send(ResEvent::First(Some(format!("{err:?}"))));
                                is_first.store(false, Ordering::SeqCst)
                            }
                        };
                    } else {
                        let ret = client
                            .chat_completions_streaming_inner(http_client, handler, data)
                            .await;
                        let first = match ret {
                            Ok(()) => None,
                            Err(err) => Some(format!("{err:?}")),
                        };
                        if is_first.load(Ordering::SeqCst) {
                            let _ = tx.send(ResEvent::First(first));
                            is_first.store(false, Ordering::SeqCst)
                        }
                        let tool_calls = handler.tool_calls().to_vec();
                        if !tool_calls.is_empty() {
                            let _ = tx.send(ResEvent::ToolCalls(tool_calls));
                        }
                    }
                    handler.done();
                }
                tokio::join!(
                    map_event(sse_rx, &tx, is_first.clone(), abort_signal),
                    chat_completions(
                        client.as_ref(),
                        &http_client,
                        &mut handler,
                        data,
                        &tx,
                        is_first
                    ),
                );
                drop(_fast_path_guard);
                drop(_admission);
            });

            let first_event = rx.recv().await;

            if let Some(ResEvent::First(Some(err))) = first_event {
                bail!("{err}");
            }

            let shared: Arc<(String, String, i64, AtomicBool)> =
                Arc::new((completion_id, model_name, created, AtomicBool::new(false)));
            let stream = UnboundedReceiverStream::new(rx);
            let stream = stream.filter_map(move |res_event| {
                let shared = shared.clone();
                async move {
                    let (completion_id, model, created, has_tool_calls) = shared.as_ref();
                    match res_event {
                        ResEvent::Text(text) => {
                            Some(Ok(create_text_frame(completion_id, model, *created, &text)))
                        }
                        ResEvent::ToolCalls(tool_calls) => {
                            has_tool_calls.store(true, Ordering::SeqCst);
                            Some(Ok(create_tool_calls_frame(
                                completion_id,
                                model,
                                *created,
                                &tool_calls,
                            )))
                        }
                        ResEvent::Done => Some(Ok(create_done_frame(
                            completion_id,
                            model,
                            *created,
                            has_tool_calls.load(Ordering::SeqCst),
                        ))),
                        _ => None,
                    }
                }
            });
            let res = Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", "text/event-stream")
                .header("Cache-Control", "no-cache")
                .header("Connection", "keep-alive")
                .body(BodyExt::boxed(StreamBody::new(stream)))?;
            Ok(res)
        } else {
            let output = client.chat_completions_inner(&http_client, data).await?;
            drop(fast_path_guard);
            drop(admission);
            let res = Response::builder()
                .header("Content-Type", "application/json")
                .body(
                    Full::new(ret_non_stream(
                        &completion_id,
                        &model_name,
                        created,
                        &output,
                    ))
                    .boxed(),
                )?;
            Ok(res)
        }
    }

    async fn embeddings(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let _admission = match self.resources.try_admit_inference() {
            Ok(guard) => guard,
            Err((res_state, msg)) => {
                return Self::admission_blocked_response(res_state, msg, status);
            }
        };
        let req_body = collect_limited_body(req, status).await?;
        let req_body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid request json, {err}"))?;

        debug!("embeddings request: {req_body}");
        let req_body = serde_json::from_value(req_body)
            .map_err(|err| anyhow!("Invalid request body, {err}"))?;

        let EmbeddingsReqBody {
            input,
            model: embedding_model_id,
        } = req_body;

        let config = Arc::new(RwLock::new(self.config.clone()));

        let embedding_model =
            Model::retrieve_model(&config.read(), &embedding_model_id, ModelType::Embedding)?;

        let texts = match input {
            EmbeddingsReqBodyInput::Single(v) => vec![v],
            EmbeddingsReqBodyInput::Multiple(v) => v,
        };
        let client = init_client(&config, Some(embedding_model))?;
        let data = client
            .embeddings(&EmbeddingsData {
                query: false,
                texts,
            })
            .await?;
        let data: Vec<_> = data
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                json!({
                        "object": "embedding",
                        "embedding": v,
                        "index": i,
                })
            })
            .collect();
        let output = json!({
            "object": "list",
            "data": data,
            "model": embedding_model_id,
            "usage": {
                "prompt_tokens": 0,
                "total_tokens": 0,
            }
        });
        let res = Response::builder()
            .header("Content-Type", "application/json")
            .body(Full::new(Bytes::from(output.to_string())).boxed())?;
        Ok(res)
    }

    async fn rerank(
        &self,
        req: hyper::Request<Incoming>,
        status: &mut StatusCode,
    ) -> Result<AppResponse> {
        let _admission = match self.resources.try_admit_inference() {
            Ok(guard) => guard,
            Err((res_state, msg)) => {
                return Self::admission_blocked_response(res_state, msg, status);
            }
        };
        let req_body = collect_limited_body(req, status).await?;
        let req_body: Value = serde_json::from_slice(&req_body)
            .map_err(|err| anyhow!("Invalid request json, {err}"))?;

        debug!("rerank request: {req_body}");
        let req_body = serde_json::from_value(req_body)
            .map_err(|err| anyhow!("Invalid request body, {err}"))?;

        let RerankReqBody {
            model: reranker_model_id,
            documents,
            query,
            top_n,
        } = req_body;

        let top_n = top_n.unwrap_or(documents.len());

        let config = Arc::new(RwLock::new(self.config.clone()));

        let reranker_model =
            Model::retrieve_model(&config.read(), &reranker_model_id, ModelType::Reranker)?;

        let client = init_client(&config, Some(reranker_model))?;
        let data = client
            .rerank(&RerankData {
                query,
                documents: documents.clone(),
                top_n,
            })
            .await?;

        let results: Vec<_> = data
            .into_iter()
            .map(|v| {
                json!({
                    "index": v.index,
                    "relevance_score": v.relevance_score,
                    "document": documents.get(v.index).map(|v| json!(v)).unwrap_or_default(),
                })
            })
            .collect();
        let output = json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "results": results,
        });
        let res = Response::builder()
            .header("Content-Type", "application/json")
            .body(Full::new(Bytes::from(output.to_string())).boxed())?;
        Ok(res)
    }
}

#[derive(Debug, Deserialize)]
struct SearchRagReqBody {
    name: String,
    input: String,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionsReqBody {
    model: String,
    messages: Vec<Value>,
    temperature: Option<f64>,
    top_p: Option<f64>,
    max_tokens: Option<isize>,
    #[serde(default)]
    stream: bool,
    tools: Option<Vec<Value>>,
}

#[derive(Debug, Deserialize)]
struct EmbeddingsReqBody {
    input: EmbeddingsReqBodyInput,
    model: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum EmbeddingsReqBodyInput {
    Single(String),
    Multiple(Vec<String>),
}

#[derive(Debug, Deserialize)]
struct RerankReqBody {
    documents: Vec<String>,
    query: String,
    model: String,
    top_n: Option<usize>,
}

#[derive(Debug)]
enum ResEvent {
    First(Option<String>),
    Text(String),
    ToolCalls(Vec<ToolCall>),
    Done,
}

async fn shutdown_signal() {
    tokio::signal::ctrl_c()
        .await
        .expect("Failed to install CTRL+C signal handler")
}

fn generate_completion_id() -> String {
    let random_id = chrono::Utc::now().nanosecond();
    format!("chatcmpl-{random_id}")
}

async fn collect_limited_body(
    req: hyper::Request<Incoming>,
    status: &mut StatusCode,
) -> Result<Bytes> {
    if req
        .headers()
        .get(http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<usize>().ok())
        .is_some_and(|len| len > MAX_API_BODY_BYTES)
    {
        *status = StatusCode::PAYLOAD_TOO_LARGE;
        bail!("Request body exceeds maximum size of {MAX_API_BODY_BYTES} bytes");
    }
    let mut body = req.into_body();
    let mut buf = Vec::new();
    while let Some(frame_res) = body.frame().await {
        let frame = frame_res?;
        if let Ok(data) = frame.into_data() {
            if buf.len().saturating_add(data.len()) > MAX_API_BODY_BYTES {
                *status = StatusCode::PAYLOAD_TOO_LARGE;
                bail!("Request body exceeds maximum size of {MAX_API_BODY_BYTES} bytes");
            }
            buf.extend_from_slice(&data);
        }
    }
    Ok(Bytes::from(buf))
}

fn is_protected_route(path: &str) -> bool {
    path == "/v1/sessions"
        || path.starts_with("/v1/sessions/")
        || path.starts_with("/v1/federation/")
        || path.starts_with("/v1/resources/")
        || path.starts_with("/v1/capabilities/")
        || path.starts_with("/v1/knowledge/")
        || path.starts_with("/v1/performance/")
        || path == "/v1/rags"
        || path == "/v1/rags/search"
        || path == "/v1/roles"
}

fn is_html_ui_route(path: &str) -> bool {
    matches!(
        path,
        "/" | "/playground" | "/playground.html" | "/arena" | "/arena.html"
    )
}

fn set_cors_header(res: &mut AppResponse, origin: Option<&str>) {
    res.headers_mut().insert(
        hyper::header::VARY,
        hyper::header::HeaderValue::from_static("Origin"),
    );
    if let Some(hv) = origin
        .filter(|o| is_allowed_origin(o))
        .and_then(|o| hyper::header::HeaderValue::from_str(o).ok())
    {
        res.headers_mut()
            .insert(hyper::header::ACCESS_CONTROL_ALLOW_ORIGIN, hv);
    }
    res.headers_mut().insert(
        hyper::header::ACCESS_CONTROL_ALLOW_METHODS,
        hyper::header::HeaderValue::from_static("GET,POST,PUT,PATCH,DELETE"),
    );
    res.headers_mut().insert(
        hyper::header::ACCESS_CONTROL_ALLOW_HEADERS,
        hyper::header::HeaderValue::from_static("Content-Type,Authorization"),
    );
}

fn create_text_frame(id: &str, model: &str, created: i64, content: &str) -> Frame<Bytes> {
    let delta = if content.is_empty() {
        json!({ "role": "assistant", "content": content })
    } else {
        json!({ "content": content })
    };
    let choice = json!({
        "index": 0,
        "delta": delta,
        "finish_reason": null,
    });
    let value = build_chat_completion_chunk_json(id, model, created, &choice);
    Frame::data(Bytes::from(format!("data: {value}\n\n")))
}

fn create_tool_calls_frame(
    id: &str,
    model: &str,
    created: i64,
    tool_calls: &[ToolCall],
) -> Frame<Bytes> {
    let chunks = tool_calls
        .iter()
        .enumerate()
        .flat_map(|(i, call)| {
            let choice1 = json!({
              "index": 0,
              "delta": {
                "role": "assistant",
                "content": null,
                "tool_calls": [
                  {
                    "index": i,
                    "id": call.id,
                    "type": "function",
                    "function": {
                      "name": call.name,
                      "arguments": ""
                    }
                  }
                ]
              },
              "finish_reason": null
            });
            let choice2 = json!({
              "index": 0,
              "delta": {
                "tool_calls": [
                  {
                    "index": i,
                    "function": {
                      "arguments": call.arguments.to_string(),
                    }
                  }
                ]
              },
              "finish_reason": null
            });
            vec![
                build_chat_completion_chunk_json(id, model, created, &choice1),
                build_chat_completion_chunk_json(id, model, created, &choice2),
            ]
        })
        .map(|v| format!("data: {v}\n\n"))
        .collect::<Vec<String>>()
        .join("");
    Frame::data(Bytes::from(chunks))
}

fn create_done_frame(id: &str, model: &str, created: i64, has_tool_calls: bool) -> Frame<Bytes> {
    let finish_reason = if has_tool_calls { "tool_calls" } else { "stop" };
    let choice = json!({
        "index": 0,
        "delta": {},
        "finish_reason": finish_reason,
    });
    let value = build_chat_completion_chunk_json(id, model, created, &choice);
    Frame::data(Bytes::from(format!("data: {value}\n\ndata: [DONE]\n\n")))
}

fn build_chat_completion_chunk_json(id: &str, model: &str, created: i64, choice: &Value) -> Value {
    json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": created,
        "model": model,
        "choices": [choice],
    })
}

fn ret_non_stream(id: &str, model: &str, created: i64, output: &ChatCompletionsOutput) -> Bytes {
    let id = output.id.as_deref().unwrap_or(id);
    let input_tokens = output.input_tokens.unwrap_or_default();
    let output_tokens = output.output_tokens.unwrap_or_default();
    let total_tokens = input_tokens + output_tokens;
    let choice = if output.tool_calls.is_empty() {
        json!({
            "index": 0,
            "message": {
                "role": "assistant",
                "content": output.text,
            },
            "logprobs": null,
            "finish_reason": "stop",
        })
    } else {
        let content = if output.text.is_empty() {
            Value::Null
        } else {
            output.text.clone().into()
        };
        let tool_calls: Vec<_> = output
            .tool_calls
            .iter()
            .map(|call| {
                json!({
                    "id": call.id,
                    "type": "function",
                    "function": {
                        "name": call.name,
                        "arguments": call.arguments.to_string(),
                    }
                })
            })
            .collect();
        json!({
            "index": 0,
            "message": {
                "role": "assistant",
                "content": content,
                "tool_calls": tool_calls,
            },
            "logprobs": null,
            "finish_reason": "tool_calls",
        })
    };
    let res_body = json!({
        "id": id,
        "object": "chat.completion",
        "created": created,
        "model": model,
        "choices": [choice],
        "usage": {
            "prompt_tokens": input_tokens,
            "completion_tokens": output_tokens,
            "total_tokens": total_tokens,
        },
    });
    Bytes::from(res_body.to_string())
}

fn ret_err<T: std::fmt::Display>(err: T) -> AppResponse {
    let data = json!({
        "error": {
            "message": err.to_string(),
            "type": "invalid_request_error",
        },
    });
    Response::builder()
        .header("Content-Type", "application/json")
        .body(Full::new(Bytes::from(data.to_string())).boxed())
        .unwrap()
}

fn parse_messages(message: Vec<Value>) -> Result<Vec<Message>> {
    let mut output = vec![];
    let mut tool_results = None;
    for (i, message) in message.into_iter().enumerate() {
        let err = || anyhow!("Failed to parse '.messages[{i}]'");
        let role = message["role"].as_str().ok_or_else(err)?;
        let content = match message.get("content") {
            Some(value) => {
                if let Some(value) = value.as_str() {
                    MessageContent::Text(value.to_string())
                } else if value.is_array() {
                    let value = serde_json::from_value(value.clone()).map_err(|_| err())?;
                    MessageContent::Array(value)
                } else if value.is_null() {
                    MessageContent::Text(String::new())
                } else {
                    return Err(err());
                }
            }
            None => MessageContent::Text(String::new()),
        };
        match role {
            "system" | "user" => {
                let role = match role {
                    "system" => MessageRole::System,
                    "user" => MessageRole::User,
                    _ => unreachable!(),
                };
                output.push(Message::new(role, content))
            }
            "assistant" => {
                let role = MessageRole::Assistant;
                match message["tool_calls"].as_array() {
                    Some(tool_calls) => {
                        if tool_results.is_some() {
                            return Err(err());
                        }
                        let mut list = vec![];
                        for tool_call in tool_calls {
                            if let (id, Some(name), Some(arguments)) = (
                                tool_call["id"].as_str().map(|v| v.to_string()),
                                tool_call["function"]["name"].as_str(),
                                tool_call["function"]["arguments"].as_str(),
                            ) {
                                let arguments =
                                    serde_json::from_str(arguments).map_err(|_| err())?;
                                list.push((id, name.to_string(), arguments));
                            } else {
                                return Err(err());
                            }
                        }
                        tool_results = Some((content.to_text(), list, vec![]));
                    }
                    None => output.push(Message::new(role, content)),
                }
            }
            "tool" => match tool_results.take() {
                Some((text, tool_calls, mut tool_values)) => {
                    let tool_call_id = message["tool_call_id"].as_str().map(|v| v.to_string());
                    let content = content.to_text();
                    let value: Value = serde_json::from_str(&content)
                        .ok()
                        .unwrap_or_else(|| content.into());

                    tool_values.push((value, tool_call_id));

                    if tool_calls.len() == tool_values.len() {
                        let mut list = vec![];
                        for ((id, name, arguments), (value, tool_call_id)) in
                            tool_calls.into_iter().zip(tool_values)
                        {
                            if id != tool_call_id {
                                return Err(err());
                            }
                            list.push(ToolResult::new(ToolCall::new(name, arguments, id), value))
                        }
                        output.push(Message::new(
                            MessageRole::Assistant,
                            MessageContent::ToolCalls(MessageContentToolCalls::new(list, text)),
                        ));
                        tool_results = None;
                    } else {
                        tool_results = Some((text, tool_calls, tool_values));
                    }
                }
                None => return Err(err()),
            },
            _ => {
                return Err(err());
            }
        }
    }

    if tool_results.is_some() {
        bail!("Invalid messages");
    }

    Ok(output)
}

fn parse_tools(tools: Option<Vec<Value>>) -> Result<Option<Vec<FunctionDeclaration>>> {
    let tools = match tools {
        Some(v) => v,
        None => return Ok(None),
    };
    let mut functions = vec![];
    for (i, tool) in tools.into_iter().enumerate() {
        if let (Some("function"), Some(function)) = (
            tool["type"].as_str(),
            tool["function"]
                .as_object()
                .and_then(|v| serde_json::from_value(json!(v)).ok()),
        ) {
            functions.push(function);
        } else {
            bail!("Failed to parse '.tools[{i}]'")
        }
    }
    Ok(Some(functions))
}

fn set_security_headers(res: &mut AppResponse) {
    res.headers_mut().insert(
        hyper::header::X_CONTENT_TYPE_OPTIONS,
        hyper::header::HeaderValue::from_static("nosniff"),
    );
    res.headers_mut().insert(
        hyper::header::X_FRAME_OPTIONS,
        hyper::header::HeaderValue::from_static("DENY"),
    );
    res.headers_mut().insert(
        hyper::header::REFERRER_POLICY,
        hyper::header::HeaderValue::from_static("no-referrer"),
    );
    res.headers_mut().insert(
        hyper::header::CACHE_CONTROL,
        hyper::header::HeaderValue::from_static("no-store"),
    );
    res.headers_mut().insert(
        hyper::header::VARY,
        hyper::header::HeaderValue::from_static("Origin"),
    );
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn is_allowed_origin(origin: &str) -> bool {
    let lower = origin.trim().to_ascii_lowercase();
    let host_port = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"));
    let Some(rest) = host_port else {
        return false;
    };
    if rest.contains('/') || rest.contains('@') {
        return false;
    }
    let host = if let Some(h) = rest.strip_prefix("[::1]") {
        if h.is_empty() || h.starts_with(':') {
            return true;
        }
        return false;
    } else {
        rest.split(':').next().unwrap_or("")
    };
    host == "127.0.0.1"
        || host == "localhost"
        || host == "lia-local.home"
        || host.ends_with(".ts.net")
}

fn session_version(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    Some(out)
}

struct SessionFileLock {
    lock_path: PathBuf,
}

impl SessionFileLock {
    fn acquire(session_path: &Path) -> Result<Self> {
        let parent = session_path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let fname = session_path
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or("session");
        let lock_path = parent.join(format!(".{fname}.lock"));

        for _ in 0..40 {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(_) => return Ok(Self { lock_path }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    if let Ok(meta) = std::fs::metadata(&lock_path) {
                        if let Ok(modified) = meta.modified() {
                            if SystemTime::now()
                                .duration_since(modified)
                                .unwrap_or_default()
                                > Duration::from_secs(15)
                            {
                                let _ = std::fs::remove_file(&lock_path);
                                continue;
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(err) => return Err(err.into()),
            }
        }
        bail!("Session is currently locked by another concurrent writer")
    }
}

impl Drop for SessionFileLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

fn inject_playground_session_token(template: &str, session_token: &str) -> String {
    template.replacen(
        "content=\"__LIA_SESSION_TOKEN__\"",
        &format!("content=\"{session_token}\""),
        1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_session_name_blocks_traversal() {
        assert_eq!(Server::validate_session_name("omarchy").unwrap(), "omarchy");
        assert_eq!(
            Server::validate_session_name("web-2026-chat").unwrap(),
            "web-2026-chat"
        );
        assert!(Server::validate_session_name("").is_err());
        assert!(Server::validate_session_name("..").is_err());
        assert!(Server::validate_session_name("../etc/passwd").is_err());
        assert!(Server::validate_session_name("%2e%2e%2fsecret").is_err());
        assert!(Server::validate_session_name("a/b").is_err());
        assert!(Server::validate_session_name("a\\b").is_err());
    }

    #[test]
    fn test_constant_time_eq() {
        assert!(constant_time_eq(b"secret-token", b"secret-token"));
        assert!(!constant_time_eq(b"secret-token", b"secret-tokeN"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }

    #[test]
    fn test_is_allowed_origin() {
        assert!(is_allowed_origin("http://127.0.0.1:18080"));
        assert!(is_allowed_origin("http://localhost:8000"));
        assert!(is_allowed_origin("https://omarchy.tail1234.ts.net:18443"));
        assert!(is_allowed_origin(
            "https://afcertus.tail050f5c.ts.net:18443"
        ));
        assert!(is_allowed_origin("https://lia-local.home"));
        assert!(is_allowed_origin("https://lia-local.home:443"));
        assert!(!is_allowed_origin("https://evil.example"));
        assert!(!is_allowed_origin("https://evil.example.com"));
        assert!(!is_allowed_origin("http://127.0.0.1.evil.com"));
        assert!(!is_allowed_origin("null"));
    }

    #[test]
    fn test_is_protected_route() {
        assert!(is_protected_route("/v1/rags"));
        assert!(is_protected_route("/v1/rags/search"));
        assert!(is_protected_route("/v1/roles"));
        assert!(is_protected_route("/v1/sessions"));
        assert!(is_protected_route("/v1/sessions/default"));
        assert!(is_protected_route("/v1/resources/status"));
        assert!(is_protected_route("/v1/federation/status"));
        assert!(is_protected_route("/v1/capabilities/discover"));
        assert!(is_protected_route("/v1/knowledge/query"));
        assert!(is_protected_route("/v1/performance/status"));
        assert!(!is_protected_route("/v1/chat/completions"));
        assert!(!is_protected_route("/v1/embeddings"));
        assert!(!is_protected_route("/v1/rerank"));
        assert!(!is_protected_route("/v1/models"));
        assert!(!is_protected_route("/playground"));
    }

    #[test]
    fn test_is_html_ui_route_and_origin_checked_cors() {
        assert!(is_html_ui_route("/"));
        assert!(is_html_ui_route("/playground"));
        assert!(is_html_ui_route("/playground.html"));
        assert!(is_html_ui_route("/arena"));
        assert!(is_html_ui_route("/arena.html"));
        assert!(!is_html_ui_route("/v1/chat/completions"));
        assert!(!is_html_ui_route("/v1/models"));

        let mut res_allowed = Response::new(Full::new(Bytes::new()).boxed());
        set_cors_header(&mut res_allowed, Some("http://127.0.0.1:18080"));
        assert_eq!(
            res_allowed
                .headers()
                .get(hyper::header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("http://127.0.0.1:18080")
        );
        assert_eq!(
            res_allowed
                .headers()
                .get(hyper::header::VARY)
                .and_then(|v| v.to_str().ok()),
            Some("Origin")
        );

        let mut res_blocked = Response::new(Full::new(Bytes::new()).boxed());
        set_cors_header(&mut res_blocked, Some("https://evil.example"));
        assert!(res_blocked
            .headers()
            .get(hyper::header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none());
        assert_eq!(
            res_blocked
                .headers()
                .get(hyper::header::VARY)
                .and_then(|v| v.to_str().ok()),
            Some("Origin")
        );

        let mut res_no_origin = Response::new(Full::new(Bytes::new()).boxed());
        set_cors_header(&mut res_no_origin, None);
        assert!(res_no_origin
            .headers()
            .get(hyper::header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none());
        assert_eq!(
            res_no_origin
                .headers()
                .get(hyper::header::VARY)
                .and_then(|v| v.to_str().ok()),
            Some("Origin")
        );
    }

    #[test]
    fn test_session_file_lock_and_version() {
        let dir = std::env::temp_dir().join(format!("lia_serve_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("test.yaml");
        std::fs::write(&p, "model: default\nmessages: []\n").unwrap();
        let v1 = session_version(&p).unwrap();
        assert_eq!(v1.len(), 64);
        {
            let _lock = SessionFileLock::acquire(&p).unwrap();
            assert!(dir.join(".test.yaml.lock").exists());
        }
        assert!(!dir.join(".test.yaml.lock").exists());
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn test_playground_session_token_injection_preserves_js_guard() {
        let token = "deadbeef0123456789abcdef01234567";
        let rendered =
            inject_playground_session_token(&String::from_utf8_lossy(PLAYGROUND_HTML), token);
        assert!(rendered.contains(&format!(
            "<meta name=\"lia-session-token\" content=\"{token}\">"
        )));
        assert!(
            !rendered.contains(&format!("token !== \"{token}\"")),
            "JS guard must never have the live session token substituted into it"
        );
        assert!(rendered.contains("x-lia-session-token"));
    }
}
