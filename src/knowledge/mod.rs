use crate::federation::{redact_secrets, FederationClient, FederationIdentity, MemoryScope};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CurationVerdict {
    Keep,
    Watch,
    Kill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CleanupAction {
    Deduplicate,
    SemanticInvalidate,
    Expire,
    Archive,
    Deindex,
    CacheClean,
    PhysicalDelete,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeEvidence {
    pub title: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub content: String,
    pub retrieved_at: String,
    pub checksum_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievalFirstResult {
    pub stage: String,
    pub query: String,
    pub reused_existing: bool,
    pub research_triggered: bool,
    pub authority: String,
    pub status: String,
    pub duration_ms: u64,
    pub existing_hits: Vec<KnowledgeEvidence>,
    pub research_evidence: Vec<KnowledgeEvidence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidate_checksum: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuratedCandidateInput {
    pub title: String,
    pub content: String,
    pub sources: Vec<String>,
    pub scope: MemoryScope,
    pub local_only: bool,
    #[serde(default)]
    pub contradictory: bool,
    #[serde(default)]
    pub expired: bool,
    #[serde(default)]
    pub duplicate: bool,
    #[serde(default)]
    pub approved_for_promotion: bool,
    #[serde(default)]
    pub skill_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurationDecision {
    pub stage: String,
    pub verdict: CurationVerdict,
    pub eligible_for_promotion: bool,
    pub promoted: bool,
    pub physical_delete_authorized: bool,
    pub checksum_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vault_artifact_ref: Option<String>,
    pub reasons: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    pub evaluated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevalidationRequest {
    pub query: String,
    #[serde(default)]
    pub expected_checksum: Option<String>,
    #[serde(default)]
    pub allow_research: bool,
    #[serde(default)]
    pub local_only: bool,
    #[serde(default)]
    pub scope: MemoryScope,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevalidationResult {
    pub stage: String,
    pub query: String,
    pub status: String,
    pub recommended_verdict: CurationVerdict,
    pub authority: String,
    pub existing_count: usize,
    pub research_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_checksum: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed_checksum: Option<String>,
    pub checksum_matched: Option<bool>,
    pub reasons: Vec<String>,
    pub duration_ms: u64,
    pub evaluated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupCandidateInput {
    pub id: String,
    pub title: String,
    pub action: CleanupAction,
    pub verdict: CurationVerdict,
    #[serde(default)]
    pub shared_profiles: Vec<String>,
    #[serde(default)]
    pub protected: bool,
    #[serde(default)]
    pub retention_policy_confirmed: bool,
    #[serde(default)]
    pub explicit_authorization: bool,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupPlanItem {
    pub id: String,
    pub title: String,
    pub requested_action: CleanupAction,
    pub approved_action: String,
    pub blocked: bool,
    pub justification: String,
    pub impact: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupPlan {
    pub dry_run: bool,
    pub total_candidates: usize,
    pub eligible_count: usize,
    pub blocked_count: usize,
    pub items: Vec<CleanupPlanItem>,
    pub generated_at: String,
}

pub struct KnowledgeLifecycleClient {
    base_url: String,
    http: Client,
}

impl KnowledgeLifecycleClient {
    pub fn new(base_url: &str, timeout_ms: u64) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_millis(timeout_ms))
            .no_proxy()
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            http,
        }
    }

    pub fn from_federation(fed: &FederationClient) -> Self {
        Self::new(fed.base_url(), 8000)
    }

    fn apply_headers(
        &self,
        mut req: reqwest::RequestBuilder,
        identity: &FederationIdentity,
        scope: MemoryScope,
    ) -> reqwest::RequestBuilder {
        req = req
            .header("X-LIA-Node-Id", &identity.node_id)
            .header("X-LIA-Actor-Id", &identity.actor_id)
            .header("X-LIA-Scope", scope.as_str());
        if let Some(ref p) = identity.profile_id {
            req = req.header("X-LIA-Profile-Id", p);
        }
        if let Some(ref ns) = identity.namespace {
            req = req.header("X-LIA-Namespace", ns);
        }
        req
    }

    /// GATE 3: Retrieval-First — queries CT112/CT113 authorized memory first;
    /// triggers CT114 research via CT112 only when existing knowledge is insufficient.
    pub async fn retrieval_first_query(
        &self,
        query: &str,
        allow_research: bool,
        local_only: bool,
        identity: &FederationIdentity,
        scope: MemoryScope,
    ) -> RetrievalFirstResult {
        let start = Instant::now();
        let now = chrono::Utc::now().to_rfc3339();
        let query = query.trim();

        if local_only || scope == MemoryScope::PrivateLocal {
            return RetrievalFirstResult {
                stage: "RETRIEVE".into(),
                query: query.to_string(),
                reused_existing: false,
                research_triggered: false,
                authority: "local-only".into(),
                status: "blocked_local_only".into(),
                duration_ms: start.elapsed().as_millis() as u64,
                existing_hits: vec![],
                research_evidence: vec![],
                candidate_checksum: None,
            };
        }

        // Step 1: Retrieve existing authorized memory from CT112 -> CT113
        let mem_url = format!("{}/agent/memory/search", self.base_url);
        let mut mem_body = json!({
            "query": query,
            "limit": 5,
            "scope": scope.as_str(),
        });
        if let Some(ref p) = identity.profile_id {
            mem_body["profile_id"] = json!(p);
        }
        if let Some(ref ns) = identity.namespace {
            mem_body["namespace"] = json!(ns);
        }

        let mut existing_hits = Vec::new();
        let mem_resp = self
            .apply_headers(self.http.post(&mem_url).json(&mem_body), identity, scope)
            .send()
            .await;

        match mem_resp {
            Ok(resp)
                if resp.status() == reqwest::StatusCode::FORBIDDEN
                    || resp.status() == reqwest::StatusCode::UNAUTHORIZED =>
            {
                return RetrievalFirstResult {
                    stage: "RETRIEVE".into(),
                    query: query.to_string(),
                    reused_existing: false,
                    research_triggered: false,
                    authority: "CT112".into(),
                    status: "access_denied".into(),
                    duration_ms: start.elapsed().as_millis() as u64,
                    existing_hits: vec![],
                    research_evidence: vec![],
                    candidate_checksum: None,
                };
            }
            Ok(resp) if resp.status().is_success() => {
                if let Ok(val) = resp.json::<Value>().await {
                    if let Some(arr) = val["items"].as_array() {
                        for item in arr.iter().take(5) {
                            let content = item["fact"]
                                .as_str()
                                .or_else(|| item["text"].as_str())
                                .or_else(|| item["content"].as_str())
                                .unwrap_or("")
                                .trim();
                            if content.is_empty() {
                                continue;
                            }
                            let title = item["subject"]
                                .as_str()
                                .or_else(|| item["source"].as_str())
                                .unwrap_or("CT113 Memory")
                                .to_string();
                            let source = item["source"]
                                .as_str()
                                .unwrap_or("CT112:/agent/memory/search")
                                .to_string();
                            existing_hits.push(KnowledgeEvidence {
                                title,
                                source,
                                url: None,
                                content: content.to_string(),
                                retrieved_at: now.clone(),
                                checksum_sha256: sha256_hex(content),
                            });
                        }
                    }
                }
            }
            Err(_) => {
                return RetrievalFirstResult {
                    stage: "RETRIEVE".into(),
                    query: query.to_string(),
                    reused_existing: false,
                    research_triggered: false,
                    authority: "CT112".into(),
                    status: "offline".into(),
                    duration_ms: start.elapsed().as_millis() as u64,
                    existing_hits: vec![],
                    research_evidence: vec![],
                    candidate_checksum: None,
                };
            }
            _ => {}
        }

        // If sufficient existing knowledge was retrieved, reuse it without triggering CT114!
        if !existing_hits.is_empty() {
            return RetrievalFirstResult {
                stage: "REUSE".into(),
                query: query.to_string(),
                reused_existing: true,
                research_triggered: false,
                authority: "CT112 -> CT113".into(),
                status: "reused".into(),
                duration_ms: start.elapsed().as_millis() as u64,
                existing_hits,
                research_evidence: vec![],
                candidate_checksum: None,
            };
        }

        if !allow_research {
            return RetrievalFirstResult {
                stage: "RETRIEVE".into(),
                query: query.to_string(),
                reused_existing: false,
                research_triggered: false,
                authority: "CT112".into(),
                status: "insufficient_no_research".into(),
                duration_ms: start.elapsed().as_millis() as u64,
                existing_hits: vec![],
                research_evidence: vec![],
                candidate_checksum: None,
            };
        }

        // Step 2: Existing knowledge insufficient -> delegate research to CT114 via CT112
        let search_url = format!("{}/lia/web/search", self.base_url);
        let search_resp = self
            .apply_headers(
                self.http.post(&search_url).json(&json!({
                    "query": query,
                    "max_results": 4,
                    "provider": "tavily",
                })),
                identity,
                scope,
            )
            .send()
            .await;

        let mut research_evidence = Vec::new();
        let mut status = "researched";
        match search_resp {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(val) = resp.json::<Value>().await {
                    if let Some(arr) = val["results"].as_array() {
                        let mut seen = HashSet::new();
                        for item in arr.iter().take(4) {
                            let content = item["snippet"]
                                .as_str()
                                .or_else(|| item["content"].as_str())
                                .unwrap_or("")
                                .trim();
                            let url = item["url"].as_str().map(|s| s.to_string());
                            let title = item["title"]
                                .as_str()
                                .unwrap_or("Research Evidence")
                                .to_string();
                            let checksum = sha256_hex(&format!(
                                "{}|{}",
                                url.as_deref().unwrap_or(""),
                                content
                            ));
                            if !content.is_empty() && seen.insert(checksum.clone()) {
                                research_evidence.push(KnowledgeEvidence {
                                    title,
                                    source: "CT112 -> CT114".into(),
                                    url,
                                    content: content.to_string(),
                                    retrieved_at: now.clone(),
                                    checksum_sha256: checksum,
                                });
                            }
                        }
                    }
                }
            }
            Err(_) => status = "offline",
            _ => status = "research_error",
        }

        let candidate_checksum = if research_evidence.is_empty() {
            None
        } else {
            let joined = research_evidence
                .iter()
                .map(|e| e.checksum_sha256.as_str())
                .collect::<Vec<_>>()
                .join("|");
            Some(sha256_hex(&joined))
        };

        RetrievalFirstResult {
            stage: "RESEARCH".into(),
            query: query.to_string(),
            reused_existing: false,
            research_triggered: true,
            authority: "CT112 -> CT114".into(),
            status: status.into(),
            duration_ms: start.elapsed().as_millis() as u64,
            existing_hits,
            research_evidence,
            candidate_checksum,
        }
    }

    pub async fn fetch_curation_queue(&self, identity: &FederationIdentity) -> Value {
        let url = format!("{}/v1/skills/review", self.base_url);
        match self
            .apply_headers(self.http.get(&url), identity, MemoryScope::Collective)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                let body = resp.json::<Value>().await.unwrap_or_else(|_| json!({}));
                json!({
                    "online": true,
                    "authority": "CT112:/v1/skills/review",
                    "queue": body,
                })
            }
            Ok(resp) => json!({
                "online": true,
                "authority": "CT112:/v1/skills/review",
                "http_status": resp.status().as_u16(),
                "queue": [],
            }),
            Err(err) => json!({
                "online": false,
                "authority": "CT112:/v1/skills/review",
                "error": err.to_string(),
                "queue": [],
            }),
        }
    }

    /// GATE 4 & 5: Evaluate CuratedCandidate (KEEP / WATCH / KILL) and promote ONLY when approved + KEEP.
    pub async fn evaluate_and_optionally_promote(
        &self,
        input: &CuratedCandidateInput,
        identity: &FederationIdentity,
    ) -> CurationDecision {
        let mut decision = evaluate_candidate(input);
        if decision.eligible_for_promotion && input.approved_for_promotion {
            if let Some(ref skill_id) = input.skill_id {
                let url = format!("{}/v1/skills/{}/promote-vault", self.base_url, skill_id);
                match self
                    .apply_headers(
                        self.http.post(&url).json(&json!({
                            "checksum_sha256": decision.checksum_sha256,
                        })),
                        identity,
                        input.scope,
                    )
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        let body = resp.json::<Value>().await.unwrap_or(Value::Null);
                        let verified_ref = body["vault_path"]
                            .as_str()
                            .or_else(|| body["vault_ref"].as_str())
                            .or_else(|| body["artifact_ref"].as_str())
                            .or_else(|| body["vault_artifact_ref"].as_str())
                            .or_else(|| body["id"].as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| {
                                format!("ct112:vault:sha256:{}", &decision.checksum_sha256[..16])
                            });
                        decision.promoted = true;
                        decision.stage = "STORE".into();
                        decision.vault_artifact_ref = Some(verified_ref);
                    }
                    Ok(resp) => {
                        let code = resp.status();
                        let detail = format!(
                            "CT112 promote-vault returned non-2xx HTTP {code}; promotion not applied"
                        );
                        decision.promoted = false;
                        decision.vault_artifact_ref = None;
                        decision.notes.push(detail.clone());
                        decision.reasons.push(detail);
                    }
                    Err(err) => {
                        let detail = format!(
                            "CT112 promote-vault request failed: {err}; promotion not applied"
                        );
                        decision.promoted = false;
                        decision.vault_artifact_ref = None;
                        decision.notes.push(detail.clone());
                        decision.reasons.push(detail);
                    }
                }
            } else {
                let detail =
                    "Promotion approved but skill_id is missing; promotion skipped".to_string();
                decision.vault_artifact_ref = None;
                decision.notes.push(detail.clone());
                decision.reasons.push(detail);
            }
        }
        decision
    }

    /// GATE 6: Revalidation — checks an existing knowledge item against CT112/CT113
    /// (and optionally CT114) to verify freshness, checksum integrity, and drift.
    pub async fn revalidate_knowledge(
        &self,
        req: &RevalidationRequest,
        identity: &FederationIdentity,
    ) -> RevalidationResult {
        let start = Instant::now();
        let evaluated_at = chrono::Utc::now().to_rfc3339();
        let query = req.query.trim();
        if req.local_only || req.scope == MemoryScope::PrivateLocal {
            return RevalidationResult {
                stage: "REVALIDATE".into(),
                query: query.to_string(),
                status: "blocked_local_only".into(),
                recommended_verdict: CurationVerdict::Watch,
                authority: "local-only".into(),
                existing_count: 0,
                research_count: 0,
                expected_checksum: req.expected_checksum.clone(),
                observed_checksum: None,
                checksum_matched: None,
                reasons: vec!["LOCAL_ONLY_PRIVACY: revalidation skipped in local-only mode".into()],
                duration_ms: start.elapsed().as_millis() as u64,
                evaluated_at,
            };
        }

        let retrieval = self
            .retrieval_first_query(query, req.allow_research, false, identity, req.scope)
            .await;

        let observed_checksum = retrieval
            .existing_hits
            .first()
            .map(|h| h.checksum_sha256.clone())
            .or_else(|| retrieval.candidate_checksum.clone());

        let checksum_matched = match (&req.expected_checksum, &observed_checksum) {
            (Some(exp), Some(obs)) => Some(exp.trim() == obs.trim()),
            _ => None,
        };

        let mut reasons = Vec::new();
        let (status, recommended_verdict) = if retrieval.status == "offline" {
            reasons.push("CT112 unreachable during revalidation".into());
            ("offline", CurationVerdict::Watch)
        } else if retrieval.status == "access_denied" {
            reasons.push("CT112 denied access during revalidation".into());
            ("access_denied", CurationVerdict::Watch)
        } else if retrieval.existing_hits.is_empty() && retrieval.research_evidence.is_empty() {
            reasons.push(
                "No matching memory or research evidence found; candidate may be stale or revoked"
                    .into(),
            );
            ("not_found", CurationVerdict::Kill)
        } else if checksum_matched == Some(true) {
            reasons.push(
                "Observed checksum matches expected checksum; knowledge remains valid".into(),
            );
            ("valid_unchanged", CurationVerdict::Keep)
        } else if checksum_matched == Some(false) {
            reasons.push(
                "Checksum drift detected against CT112/CT113; hold in WATCH for curation review"
                    .into(),
            );
            ("drift_detected", CurationVerdict::Watch)
        } else if !retrieval.existing_hits.is_empty() {
            reasons.push("Verified in CT112/CT113 authorized memory".into());
            ("verified", CurationVerdict::Keep)
        } else {
            reasons.push(
                "Only fresh CT114 research evidence found; requires curation before promotion"
                    .into(),
            );
            ("research_only", CurationVerdict::Watch)
        };

        RevalidationResult {
            stage: "REVALIDATE".into(),
            query: query.to_string(),
            status: status.into(),
            recommended_verdict,
            authority: retrieval.authority,
            existing_count: retrieval.existing_hits.len(),
            research_count: retrieval.research_evidence.len(),
            expected_checksum: req.expected_checksum.clone(),
            observed_checksum,
            checksum_matched,
            reasons,
            duration_ms: start.elapsed().as_millis() as u64,
            evaluated_at,
        }
    }
}

/// Deterministic SystemOne curation rubric: KEEP / WATCH / KILL.
/// KILL never authorizes automatic physical deletion.
pub fn evaluate_candidate(input: &CuratedCandidateInput) -> CurationDecision {
    let evaluated_at = chrono::Utc::now().to_rfc3339();
    let sanitized = redact_secrets(input.content.trim());
    let checksum_sha256 = sha256_hex(&format!("{}|{}", input.title.trim(), sanitized));
    let mut reasons = Vec::new();

    if input.local_only || input.scope == MemoryScope::PrivateLocal {
        reasons.push("LOCAL_ONLY_PRIVACY: private content is ineligible for federation".into());
        return CurationDecision {
            stage: "CURATE".into(),
            verdict: CurationVerdict::Kill,
            eligible_for_promotion: false,
            promoted: false,
            physical_delete_authorized: false,
            checksum_sha256,
            vault_artifact_ref: None,
            reasons,
            notes: Vec::new(),
            evaluated_at,
        };
    }

    if input.duplicate || input.expired || sanitized.is_empty() {
        if input.duplicate {
            reasons.push("Duplicate content detected via checksum/fingerprint".into());
        }
        if input.expired {
            reasons.push(
                "Temporal validity expired; candidate marked KILL (dry-run review only)".into(),
            );
        }
        if sanitized.is_empty() {
            reasons.push("Empty content".into());
        }
        return CurationDecision {
            stage: "CURATE".into(),
            verdict: CurationVerdict::Kill,
            eligible_for_promotion: false,
            promoted: false,
            physical_delete_authorized: false,
            checksum_sha256,
            vault_artifact_ref: None,
            reasons,
            notes: Vec::new(),
            evaluated_at,
        };
    }

    if input.contradictory || input.sources.is_empty() {
        if input.contradictory {
            reasons.push(
                "Contradictory evidence detected; requires human/SystemOne revalidation".into(),
            );
        }
        if input.sources.is_empty() {
            reasons.push("Missing provenance/sources; held in WATCH".into());
        }
        return CurationDecision {
            stage: "CURATE".into(),
            verdict: CurationVerdict::Watch,
            eligible_for_promotion: false,
            promoted: false,
            physical_delete_authorized: false,
            checksum_sha256,
            vault_artifact_ref: None,
            reasons,
            notes: Vec::new(),
            evaluated_at,
        };
    }

    reasons.push("Verified provenance, non-duplicate, valid scope -> KEEP".into());
    CurationDecision {
        stage: "CURATE".into(),
        verdict: CurationVerdict::Keep,
        eligible_for_promotion: true,
        promoted: false,
        physical_delete_authorized: false,
        checksum_sha256,
        vault_artifact_ref: None,
        reasons,
        notes: Vec::new(),
        evaluated_at,
    }
}

/// GATE 7: Governed Knowledge Cleanup (always dry-run by default).
/// Never treats KILL as automatic physical deletion; protects shared/referenced artifacts.
pub fn build_governed_cleanup_plan(candidates: &[CleanupCandidateInput]) -> CleanupPlan {
    let mut items = Vec::with_capacity(candidates.len());
    let mut eligible_count = 0usize;
    let mut blocked_count = 0usize;

    for c in candidates {
        let is_shared = c.shared_profiles.len() > 1;
        let is_physical = c.action == CleanupAction::PhysicalDelete;

        let (blocked, approved_action, justification, impact) = if c.protected {
            (
                true,
                "BLOCKED_PROTECTED".to_string(),
                "Artifact is marked protected; cleanup blocked".to_string(),
                "No changes (protected artifact preserved)".to_string(),
            )
        } else if is_shared
            && matches!(
                c.action,
                CleanupAction::PhysicalDelete | CleanupAction::Deindex
            )
        {
            (
                true,
                "BLOCKED_SHARED_REFERENCE".to_string(),
                format!(
                    "Referenced by multiple profiles ({}); cannot delete or deindex shared artifact",
                    c.shared_profiles.join(", ")
                ),
                "Shared cross-profile references preserved".to_string(),
            )
        } else if is_physical && (!c.retention_policy_confirmed || !c.explicit_authorization) {
            (
                true,
                "BLOCKED_KILL_NOT_PHYSICAL_DELETE".to_string(),
                "KILL verdict never authorizes automatic physical deletion; requires confirmed retention policy + explicit authorization".to_string(),
                "Recommended safe downgrade: ARCHIVE or DEINDEX in dry-run".to_string(),
            )
        } else {
            (
                false,
                format!("DRY_RUN_{:?}", c.action).to_ascii_uppercase(),
                if c.reason.trim().is_empty() {
                    format!("Candidate eligible under verdict {:?}", c.verdict)
                } else {
                    c.reason.clone()
                },
                "Dry-run only: zero destructive mutations applied".to_string(),
            )
        };

        if blocked {
            blocked_count += 1;
        } else {
            eligible_count += 1;
        }

        items.push(CleanupPlanItem {
            id: c.id.clone(),
            title: c.title.clone(),
            requested_action: c.action,
            approved_action,
            blocked,
            justification,
            impact,
        });
    }

    CleanupPlan {
        dry_run: true,
        total_candidates: items.len(),
        eligible_count,
        blocked_count,
        items,
        generated_at: chrono::Utc::now().to_rfc3339(),
    }
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_curation_keep_watch_kill() {
        let keep = evaluate_candidate(&CuratedCandidateInput {
            title: "CT112 Architecture".into(),
            content: "CT112 is the canonical SystemOne governance gateway.".into(),
            sources: vec!["CT112:/health".into()],
            scope: MemoryScope::Collective,
            local_only: false,
            contradictory: false,
            expired: false,
            duplicate: false,
            approved_for_promotion: false,
            skill_id: None,
        });
        assert_eq!(keep.verdict, CurationVerdict::Keep);
        assert!(keep.eligible_for_promotion);
        assert!(keep.vault_artifact_ref.is_none());
        assert!(!keep.physical_delete_authorized);

        let watch = evaluate_candidate(&CuratedCandidateInput {
            title: "Contradictory Note".into(),
            content: "Two conflicting claims.".into(),
            sources: vec!["CT114".into()],
            scope: MemoryScope::Collective,
            local_only: false,
            contradictory: true,
            expired: false,
            duplicate: false,
            approved_for_promotion: false,
            skill_id: None,
        });
        assert_eq!(watch.verdict, CurationVerdict::Watch);
        assert!(!watch.eligible_for_promotion);

        let kill_private = evaluate_candidate(&CuratedCandidateInput {
            title: "Private Note".into(),
            content: "Secret local note".into(),
            sources: vec!["local".into()],
            scope: MemoryScope::PrivateLocal,
            local_only: true,
            contradictory: false,
            expired: false,
            duplicate: false,
            approved_for_promotion: true,
            skill_id: None,
        });
        assert_eq!(kill_private.verdict, CurationVerdict::Kill);
        assert!(!kill_private.eligible_for_promotion);
        assert!(!kill_private.physical_delete_authorized);
    }

    #[test]
    fn test_governed_cleanup_blocks_kill_physical_delete_and_shared_refs() {
        let plan = build_governed_cleanup_plan(&[
            CleanupCandidateInput {
                id: "doc-1".into(),
                title: "Expired cache".into(),
                action: CleanupAction::PhysicalDelete,
                verdict: CurationVerdict::Kill,
                shared_profiles: vec!["engenharia".into()],
                protected: false,
                retention_policy_confirmed: false,
                explicit_authorization: false,
                reason: "expired".into(),
            },
            CleanupCandidateInput {
                id: "doc-2".into(),
                title: "Shared architecture doc".into(),
                action: CleanupAction::Deindex,
                verdict: CurationVerdict::Kill,
                shared_profiles: vec!["engenharia".into(), "hermes".into()],
                protected: false,
                retention_policy_confirmed: true,
                explicit_authorization: true,
                reason: "duplicate".into(),
            },
            CleanupCandidateInput {
                id: "doc-3".into(),
                title: "Duplicate cache entry".into(),
                action: CleanupAction::Deduplicate,
                verdict: CurationVerdict::Kill,
                shared_profiles: vec!["engenharia".into()],
                protected: false,
                retention_policy_confirmed: true,
                explicit_authorization: true,
                reason: "exact duplicate checksum".into(),
            },
        ]);
        assert!(plan.dry_run);
        assert_eq!(plan.total_candidates, 3);
        assert_eq!(plan.blocked_count, 2);
        assert_eq!(plan.eligible_count, 1);
        assert!(plan.items[0].blocked);
        assert!(plan.items[1].blocked);
        assert!(!plan.items[2].blocked);
    }

    #[tokio::test]
    async fn test_promotion_failure_leaves_vault_ref_none_and_records_note() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let identity = FederationIdentity::from_config(None, None);
        let input = CuratedCandidateInput {
            title: "Verified Runbook".into(),
            content: "Canonical runbook content for promotion verification.".into(),
            sources: vec!["CT112:/health".into()],
            scope: MemoryScope::Collective,
            local_only: false,
            contradictory: false,
            expired: false,
            duplicate: false,
            approved_for_promotion: true,
            skill_id: Some("skill-42".into()),
        };

        // 1. Unreachable CT112 endpoint -> vault_artifact_ref must be None and error recorded in notes.
        let unreachable = KnowledgeLifecycleClient::new("http://127.0.0.1:19997", 500);
        let failed = unreachable
            .evaluate_and_optionally_promote(&input, &identity)
            .await;
        assert_eq!(failed.verdict, CurationVerdict::Keep);
        assert!(!failed.promoted);
        assert!(failed.vault_artifact_ref.is_none());
        assert!(failed
            .notes
            .iter()
            .any(|n| n.contains("promote-vault request failed")));

        // 2. Non-2xx response -> vault_artifact_ref must be None and HTTP error recorded in notes.
        let err_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let err_addr = err_listener.local_addr().unwrap();
        let err_server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = err_listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let resp =
                    "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        let bad_gateway = KnowledgeLifecycleClient::new(&format!("http://{err_addr}"), 2000);
        let non_2xx = bad_gateway
            .evaluate_and_optionally_promote(&input, &identity)
            .await;
        assert!(!non_2xx.promoted);
        assert!(non_2xx.vault_artifact_ref.is_none());
        assert!(non_2xx.notes.iter().any(|n| n.contains("502")));
        let _ = err_server.join();

        // 3. Verified 2xx response with CT112 vault_path -> populates vault_artifact_ref and promotes.
        let ok_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let ok_addr = ok_listener.local_addr().unwrap();
        let ok_server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = ok_listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let body = r#"{"status":"ok","vault_path":"/srv/storage/AFCERTUS/vault/Knowledge/LiaOS/Skills/verified-42.md"}"#;
                let len = body.len();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}"
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        let ok_client = KnowledgeLifecycleClient::new(&format!("http://{ok_addr}"), 2000);
        let promoted = ok_client
            .evaluate_and_optionally_promote(&input, &identity)
            .await;
        assert!(promoted.promoted);
        assert_eq!(promoted.stage, "STORE");
        assert_eq!(
            promoted.vault_artifact_ref.as_deref(),
            Some("/srv/storage/AFCERTUS/vault/Knowledge/LiaOS/Skills/verified-42.md")
        );
        assert!(promoted.notes.is_empty());
        let _ = ok_server.join();
    }

    #[tokio::test]
    async fn test_revalidate_knowledge_unchanged_and_drift() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 2048];
                    let _ = stream.read(&mut buf);
                    let body =
                        r#"{"items":[{"subject":"CT112","fact":"CT112 canonical gateway"}]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
            }
        });

        let client = KnowledgeLifecycleClient::new(&format!("http://{addr}"), 2000);
        let identity = FederationIdentity::from_config(None, None);
        let expected = sha256_hex("CT112 canonical gateway");

        let ok = client
            .revalidate_knowledge(
                &RevalidationRequest {
                    query: "CT112".into(),
                    expected_checksum: Some(expected),
                    allow_research: false,
                    local_only: false,
                    scope: MemoryScope::Collective,
                },
                &identity,
            )
            .await;
        assert_eq!(ok.status, "valid_unchanged");
        assert_eq!(ok.recommended_verdict, CurationVerdict::Keep);
        assert_eq!(ok.checksum_matched, Some(true));

        let drift = client
            .revalidate_knowledge(
                &RevalidationRequest {
                    query: "CT112".into(),
                    expected_checksum: Some("0000deadbeef".into()),
                    allow_research: false,
                    local_only: false,
                    scope: MemoryScope::Collective,
                },
                &identity,
            )
            .await;
        assert_eq!(drift.status, "drift_detected");
        assert_eq!(drift.recommended_verdict, CurationVerdict::Watch);
        assert_eq!(drift.checksum_matched, Some(false));
        let _ = server.join();
    }
}
