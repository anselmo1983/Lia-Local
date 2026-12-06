use anyhow::{Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

pub const DEFAULT_SYSTEMONE_URL: &str = "http://192.168.18.112:8112";
pub const DEFAULT_FEDERATION_TIMEOUT_MS: u64 = 3500;
pub const DEFAULT_CONTEXT_WINDOW: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CognitiveMode {
    #[default]
    Local,
    LocalRag,
    Memory,
    Research,
    SystemOne,
    Hybrid,
}

impl CognitiveMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::LocalRag => "local-rag",
            Self::Memory => "memory",
            Self::Research => "research",
            Self::SystemOne => "systemone",
            Self::Hybrid => "hybrid",
        }
    }

    pub fn uses_federation(&self) -> bool {
        matches!(
            self,
            Self::Memory | Self::Research | Self::SystemOne | Self::Hybrid
        )
    }

    pub fn all() -> &'static [Self] {
        &[
            Self::Local,
            Self::LocalRag,
            Self::Memory,
            Self::Research,
            Self::SystemOne,
            Self::Hybrid,
        ]
    }
}

impl fmt::Display for CognitiveMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CognitiveMode {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "local" => Ok(Self::Local),
            "local-rag" | "local_rag" | "rag" => Ok(Self::LocalRag),
            "memory" | "ct113" => Ok(Self::Memory),
            "research" | "ct114" => Ok(Self::Research),
            "systemone" | "system-one" | "ct112" => Ok(Self::SystemOne),
            "hybrid" => Ok(Self::Hybrid),
            other => anyhow::bail!(
                "Invalid cognitive mode '{other}'. Expected one of: local, local-rag, memory, research, systemone, hybrid"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenBudget {
    pub context_window: usize,
    pub system_and_output_tokens: usize,
    pub history_tokens: usize,
    pub local_rag_tokens: usize,
    pub federated_context_tokens: usize,
}

impl TokenBudget {
    pub fn for_context_window(max_input_tokens: Option<usize>) -> Self {
        let window = max_input_tokens.unwrap_or(DEFAULT_CONTEXT_WINDOW).max(2048);
        Self {
            context_window: window,
            system_and_output_tokens: (window * 20) / 100,
            history_tokens: (window * 45) / 100,
            local_rag_tokens: (window * 15) / 100,
            federated_context_tokens: (window * 20) / 100,
        }
    }
}

pub fn truncate_to_token_budget(text: &str, max_tokens: usize) -> String {
    let max_chars = max_tokens.saturating_mul(4);
    if max_chars == 0 || text.is_empty() {
        return String::new();
    }
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let truncated: String = text.chars().take(max_chars).collect();
    format!("{truncated}\n...[truncated to fit dynamic token budget]")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FederationStatusInfo {
    pub state: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FederatedContextResult {
    pub text: String,
    pub sources: Vec<String>,
    pub status: FederationStatusInfo,
}

impl FederatedContextResult {
    pub fn skipped() -> Self {
        Self {
            text: String::new(),
            sources: vec![],
            status: FederationStatusInfo {
                state: "local".into(),
                detail: None,
            },
        }
    }

    pub fn offline(reason: impl Into<String>) -> Self {
        Self {
            text: String::new(),
            sources: vec![],
            status: FederationStatusInfo {
                state: "offline".into(),
                detail: Some(reason.into()),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingIngestItem {
    pub timestamp: String,
    pub session: String,
    pub source: String,
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestOutcome {
    Skipped,
    Sent,
    Spooled,
}

#[derive(Debug, Clone)]
pub struct FederationClient {
    base_url: String,
    client: Client,
}

impl FederationClient {
    pub fn new(base_url: Option<&str>, timeout_ms: Option<u64>) -> Result<Self> {
        let env_url = std::env::var("LIA_SYSTEMONE_URL").ok();
        let url = base_url
            .map(|s| s.to_string())
            .or(env_url)
            .unwrap_or_else(|| DEFAULT_SYSTEMONE_URL.to_string())
            .trim_end_matches('/')
            .to_string();
        let timeout = Duration::from_millis(timeout_ms.unwrap_or(DEFAULT_FEDERATION_TIMEOUT_MS));
        let client = Client::builder()
            .timeout(timeout)
            .no_proxy()
            .build()
            .context("Failed to build CT112 federation HTTP client")?;
        Ok(Self {
            base_url: url,
            client,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub async fn health_check(&self) -> bool {
        let url = format!("{}/health", self.base_url);
        match self
            .client
            .get(&url)
            .timeout(Duration::from_millis(1500))
            .send()
            .await
        {
            Ok(resp) => resp.status().is_success(),
            Err(_) => false,
        }
    }

    pub async fn fetch_context(
        &self,
        mode: CognitiveMode,
        query: &str,
        budget: &TokenBudget,
    ) -> FederatedContextResult {
        if !mode.uses_federation() || query.trim().is_empty() {
            return FederatedContextResult::skipped();
        }

        let res = match mode {
            CognitiveMode::Memory => self.fetch_memory(query).await,
            CognitiveMode::Research => self.fetch_research(query).await,
            CognitiveMode::SystemOne => self.fetch_systemone(query).await,
            CognitiveMode::Hybrid => self.fetch_hybrid(query).await,
            CognitiveMode::Local | CognitiveMode::LocalRag => return FederatedContextResult::skipped(),
        };

        match res {
            Ok((raw_text, sources)) => {
                let text = truncate_to_token_budget(&raw_text, budget.federated_context_tokens);
                FederatedContextResult {
                    text,
                    sources,
                    status: FederationStatusInfo {
                        state: "online".into(),
                        detail: Some(format!("CT112 ({mode})")),
                    },
                }
            }
            Err(err) => {
                warn!("CT112 federation unavailable for mode '{mode}': {err}");
                FederatedContextResult::offline(err.to_string())
            }
        }
    }

    async fn fetch_memory(&self, query: &str) -> Result<(String, Vec<String>)> {
        let mem_url = format!("{}/agent/memory/search", self.base_url);
        let graph_url = format!("{}/agent/graph/query_context", self.base_url);

        let mem_fut = async {
            let resp = self
                .client
                .post(&mem_url)
                .json(&json!({ "query": query, "limit": 6 }))
                .send()
                .await?
                .error_for_status()?;
            resp.json::<Value>().await.map_err(anyhow::Error::from)
        };

        let graph_fut = async {
            let resp = self
                .client
                .get(&graph_url)
                .query(&[("query", query)])
                .send()
                .await?
                .error_for_status()?;
            resp.json::<Value>().await.map_err(anyhow::Error::from)
        };

        let (mem_res, graph_res) = tokio::join!(mem_fut, graph_fut);
        let mut sections = vec![];
        let mut sources = vec![];

        if let Ok(val) = mem_res {
            let rendered = extract_readable_context(&val);
            if !rendered.is_empty() {
                sections.push(format!("### Semantic Memory (CT112 -> CT113)\n{rendered}"));
                sources.push("CT112:/agent/memory/search".into());
            }
        } else if let Err(ref err) = mem_res {
            if graph_res.is_err() {
                return Err(anyhow::anyhow!("CT112 memory & graph search failed: {err}"));
            }
        }

        if let Ok(val) = graph_res {
            let rendered = extract_readable_context(&val);
            if !rendered.is_empty() {
                sections.push(format!("### Graph Context (CT112 -> CT113)\n{rendered}"));
                sources.push("CT112:/agent/graph/query_context".into());
            }
        }

        Ok((sections.join("\n\n"), sources))
    }

    async fn fetch_research(&self, query: &str) -> Result<(String, Vec<String>)> {
        let url = format!("{}/lia/web/search", self.base_url);
        let resp = self
            .client
            .post(&url)
            .json(&json!({
                "query": query,
                "max_results": 5,
                "provider": "tavily"
            }))
            .send()
            .await?
            .error_for_status()?;
        let val: Value = resp.json().await?;
        let rendered = extract_readable_context(&val);
        let sources = vec!["CT112:/lia/web/search".into()];
        if rendered.is_empty() {
            Ok((String::new(), sources))
        } else {
            Ok((format!("### Web Research (CT112 -> CT114)\n{rendered}"), sources))
        }
    }

    async fn fetch_systemone(&self, query: &str) -> Result<(String, Vec<String>)> {
        let url = format!("{}/agent/decision/systemone_v1", self.base_url);
        let resp = self
            .client
            .post(&url)
            .json(&json!({ "query": query }))
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                let val: Value = r.json().await?;
                let rendered = extract_readable_context(&val);
                Ok((
                    if rendered.is_empty() {
                        String::new()
                    } else {
                        format!("### SystemOne Context (CT112)\n{rendered}")
                    },
                    vec!["CT112:/agent/decision/systemone_v1".into()],
                ))
            }
            _ => self.fetch_hybrid(query).await,
        }
    }

    async fn fetch_hybrid(&self, query: &str) -> Result<(String, Vec<String>)> {
        let url = format!("{}/agent/hybrid/context", self.base_url);
        let resp = self
            .client
            .get(&url)
            .query(&[("query", query)])
            .send()
            .await?
            .error_for_status()?;
        let val: Value = resp.json().await?;
        let rendered = extract_readable_context(&val);
        let sources = vec!["CT112:/agent/hybrid/context".into()];
        if rendered.is_empty() {
            Ok((String::new(), sources))
        } else {
            Ok((format!("### Hybrid Federated Context (CT112)\n{rendered}"), sources))
        }
    }

    pub async fn ingest_summary(
        &self,
        spool_path: &Path,
        session_name: &str,
        summary: &str,
        local_only: bool,
    ) -> IngestOutcome {
        let summary = summary.trim();
        if local_only || session_name.is_empty() || session_name == "temp" || summary.is_empty() {
            return IngestOutcome::Skipped;
        }

        let item = PendingIngestItem {
            timestamp: chrono::Utc::now().to_rfc3339(),
            session: session_name.to_string(),
            source: format!("lia-local-ai:session:{session_name}"),
            kind: "episode_summary".to_string(),
            text: summary.to_string(),
        };

        if self.send_ingest_item(&item).await.is_ok() {
            // Best-effort drain of any previously spooled entries when online.
            let _ = self.drain_spool(spool_path).await;
            IngestOutcome::Sent
        } else {
            if let Err(err) = append_spool_item(spool_path, &item) {
                warn!("Failed to append to offline ingest spool: {err}");
            }
            IngestOutcome::Spooled
        }
    }

    async fn send_ingest_item(&self, item: &PendingIngestItem) -> Result<()> {
        let url = format!("{}/agent/memory/write3", self.base_url);
        self.client
            .post(&url)
            .json(&json!({
                "text": item.text,
                "source": item.source,
                "kind": item.kind,
            }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    pub async fn drain_spool(&self, spool_path: &Path) -> usize {
        let content = match fs::read_to_string(spool_path) {
            Ok(c) if !c.trim().is_empty() => c,
            _ => return 0,
        };

        let mut remaining = Vec::new();
        let mut sent = 0usize;

        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            match serde_json::from_str::<PendingIngestItem>(line) {
                Ok(item) => {
                    if self.send_ingest_item(&item).await.is_ok() {
                        sent += 1;
                    } else {
                        remaining.push(line.to_string());
                    }
                }
                Err(_) => {
                    // Drop malformed lines to avoid permanent poison pill.
                }
            }
        }

        if sent > 0 {
            if remaining.is_empty() {
                let _ = fs::remove_file(spool_path);
            } else {
                let _ = write_spool_atomic(spool_path, &remaining);
            }
        }
        sent
    }
}

pub fn default_spool_path(config_dir: &Path) -> PathBuf {
    config_dir.join("pending_ingest.jsonl")
}

pub fn append_spool_item(spool_path: &Path, item: &PendingIngestItem) -> Result<()> {
    if let Some(parent) = spool_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let line = serde_json::to_string(item)?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(spool_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(spool_path, fs::Permissions::from_mode(0o600));
    }
    writeln!(file, "{line}")?;
    Ok(())
}

fn write_spool_atomic(spool_path: &Path, lines: &[String]) -> Result<()> {
    let parent = spool_path.parent().unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(
        ".pending_ingest.{}.tmp",
        std::process::id()
    ));
    let mut body = lines.join("\n");
    body.push('\n');
    fs::write(&tmp, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, spool_path)?;
    Ok(())
}

fn extract_readable_context(val: &Value) -> String {
    if let Some(s) = val.as_str() {
        return s.trim().to_string();
    }
    if let Some(obj) = val.as_object() {
        for key in ["context_text", "context", "summary", "answer", "text"] {
            if let Some(s) = obj.get(key).and_then(|v| v.as_str()) {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_string();
                }
            }
        }
        for key in ["results", "items", "memories", "hits", "documents", "data"] {
            if let Some(arr) = obj.get(key).and_then(|v| v.as_array()) {
                let mut lines = Vec::new();
                for item in arr.iter().take(8) {
                    if let Some(s) = item.as_str() {
                        lines.push(format!("- {}", s.trim()));
                    } else if let Some(io) = item.as_object() {
                        let title = io
                            .get("title")
                            .or_else(|| io.get("source"))
                            .or_else(|| io.get("name"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let url = io.get("url").and_then(|v| v.as_str()).unwrap_or("");
                        let content = io
                            .get("content")
                            .or_else(|| io.get("snippet"))
                            .or_else(|| io.get("text"))
                            .or_else(|| io.get("summary"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        if !content.is_empty() || !title.is_empty() {
                            let mut entry = String::from("- ");
                            if !title.is_empty() {
                                entry.push_str(title.trim());
                                if !url.is_empty() {
                                    entry.push_str(&format!(" ({url})"));
                                }
                                entry.push_str(": ");
                            }
                            entry.push_str(content.trim());
                            lines.push(entry);
                        }
                    }
                }
                if !lines.is_empty() {
                    return lines.join("\n");
                }
            }
        }
    }
    let compact = serde_json::to_string_pretty(val).unwrap_or_default();
    if compact == "{}" || compact == "[]" || compact == "null" {
        String::new()
    } else {
        compact
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cognitive_mode_parse() {
        assert_eq!(CognitiveMode::from_str("local").unwrap(), CognitiveMode::Local);
        assert_eq!(CognitiveMode::from_str("local-rag").unwrap(), CognitiveMode::LocalRag);
        assert_eq!(CognitiveMode::from_str("memory").unwrap(), CognitiveMode::Memory);
        assert_eq!(CognitiveMode::from_str("research").unwrap(), CognitiveMode::Research);
        assert_eq!(CognitiveMode::from_str("systemone").unwrap(), CognitiveMode::SystemOne);
        assert_eq!(CognitiveMode::from_str("hybrid").unwrap(), CognitiveMode::Hybrid);
        assert!(CognitiveMode::from_str("invalid").is_err());
    }

    #[test]
    fn test_dynamic_token_budget() {
        let b8k = TokenBudget::for_context_window(Some(8192));
        assert_eq!(b8k.history_tokens, (8192 * 45) / 100);
        assert_eq!(b8k.federated_context_tokens, (8192 * 20) / 100);

        let b64k = TokenBudget::for_context_window(Some(65536));
        assert_eq!(b64k.history_tokens, (65536 * 45) / 100);
        assert_eq!(b64k.local_rag_tokens, (65536 * 15) / 100);
    }

    #[test]
    fn test_truncate_utf8_safe() {
        let text = "áéíóú ".repeat(100);
        let out = truncate_to_token_budget(&text, 10);
        assert!(out.contains("truncated"));
    }

    #[test]
    fn test_spool_append_roundtrip() {
        let dir = std::env::temp_dir().join(format!("lia_spool_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("pending_ingest.jsonl");
        let _ = fs::remove_file(&path);

        let item = PendingIngestItem {
            timestamp: "2026-12-06T00:00:00Z".into(),
            session: "omarchy".into(),
            source: "lia-local-ai:session:omarchy".into(),
            kind: "episode_summary".into(),
            text: "Decided to use CT112 as single federation gateway.".into(),
        };
        append_spool_item(&path, &item).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        let parsed: PendingIngestItem = serde_json::from_str(raw.trim()).unwrap();
        assert_eq!(parsed.session, "omarchy");
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);
    }
}
