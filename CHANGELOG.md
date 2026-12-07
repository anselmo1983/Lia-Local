# Changelog

All notable changes to **LIA Local AI** (fork of `sigoden/aichat` `v0.30.0`) are documented in this file.

## [0.30.0-lia.s06.2] - 2026-12-07 (S06.2 Canonical Resource Authority)

### Fixed
- **Canonical Resource Authority Delegation (`src/resources/mod.rs`, `assets/playground.html`):**
  - Delegated `status()`, `release_resources()`, `reserve_studio()`, and `resume_ai()` to the canonical Fabric `lia-fabric-resources/1` contract on `lia-model-gateway.service` (`GET /v1/resources`, `POST /v1/resources/{release,reserve,resume}`), eliminating the S06.1 false-positive `llama.cpp: unloaded` bug.
  - Hardened standalone `unload_llama()` fallback to verify `/health` offline before reporting `unloaded`.
  - Updated Resource Control Center UI to display canonical authority, Fabric state, resident model/runtime, active reservation, real reclaimed VRAM/RAM, and explicit `BUSY`/`DENIED`/`GATEWAY_UNAVAILABLE` refusal reasons.
  - Added `resources::tests::test_fabric_resource_delegation_contract` unit test.
- **Physical & Federated Closure:** Verified physical VRAM/RAM unload across Ollama (`5,189 MiB`), llama.cpp (`9,669 MiB`), and PolyStrata (`12,592 MiB`), global `FABRIC_STUDIO_RESERVED` isolation, `CT201` Hermes terminal job completion (`status=completed`), and `CT112` SystemOne canonical policy (`HOLD_POLICY` with `HTTP 403 local_only` preserved).

## [0.30.0-lia.9d74ad2] - 2026-12-07 (PR #6 — S05.1 / S06.1)

### Fixed (P0 / P1 Production Functional Recovery)
- **Session Token Injection (`src/serve.rs`, `assets/playground.html`):** Replaced global `str::replace("__LIA_SESSION_TOKEN__", ...)` with scoped `replacen("content=\"__LIA_SESSION_TOKEN__\"", ..., 1)` and hardened the JS guard (`!token.startsWith("__LIA_SESSION_")`), eliminating `401 Unauthorized` across all protected Web UI API endpoints. Added unit regression test `test_playground_session_token_injection_preserves_js_guard`.
- **Durable Session Persistence (`src/config/session.rs`, `src/serve.rs`, `assets/playground.html`):** Added backward-compatible `cognitive_mode` and `rag` persistence in session YAML, concrete model ID resolution on save, serialized save queue (`_saveChain`), visible `Saving… / ✓ Saved / ✕ Save failed` indicator with `Retry save` recovery, partial transcript save on stream abort, auto-restore of last active session on reload/reopen, and true `0 sessions` empty state.
- **Cognitive Modes & Federation Runtime Visibility (`src/serve.rs`, `assets/playground.html`):** Added per-authority status map (`CT112`, `CT113`, `CT114`, `CT201`, `CT202`, `CT220`) with explicit state taxonomy (`NOT_CONFIGURED`, `NOT_CHECKED`, `CONNECTING`, `ONLINE`, `DEGRADED`, `OFFLINE`, `UNAUTHORIZED`, `LOCAL_ONLY`), requested vs executed mode trace with provenance & fallback indicators, and context/federation latency metrics.
- **Resource Control UI Contract (`assets/playground.html`):** Fixed `STUDIO_RESERVED` badge/chip detection to match backend state.

### Documentation & GitOps (S06.1 Final Closure)
- Updated `docs/ARCHITECTURE_AND_OPERATIONS.md`, `docs/GITOPS_GOVERNANCE.md`, and `CHANGELOG.md` with S05.1/S06.1 acceptance evidence, cold vs warm TTFT baseline (`24.3s` cold vs `75–84ms` warm), token regression ADR, Fabric unload boundary, and PR #1–#6 reconciliation.
- Created annotated recovery tag `lia-v0.30.0-s05.1` (`9d74ad2`) and removed merged branch `fix/s05-1-functional-recovery`.

## [0.30.0-lia.s06] - 2026-12-07

### Consolidated into Canonical `main` (S06)
- **Cognitive Federation & Hardened Sessions (M1–M9, F10, F10.1, F10.2, F10.3):**
  - Integrated `lia/cognitive-federation-m9` (`6d0a84d`), preserving protected production baseline `0.30.0-lia.6b86436` (`6b864361ec8ce12b7f5ad083c9a2afbe3dcb93d2`) as a direct commit ancestor.
  - Full LIA OS contract integration: CT112 SystemOne, CT113 Memory/Knowledge, CT114 Research, CT201 Hermes Agent Runs API, CT202 Knowledge Vault, and CT220 MCP Hub (HTTP + stdio JSON-RPC).
  - GPU & RAM Resource Controller (`src/resources/mod.rs`) with Release GPU & RAM, Studio Mode admission blocking, Resume AI, live telemetry, and idle-unload policy.
  - Federated Knowledge Lifecycle (`src/knowledge/mod.rs`) with retrieval-first queries, SystemOne curation, Vault checksums, revalidation, and governed dry-run cleanup.
  - Performance Governance F10.3 (`src/perf/mod.rs`, `scripts/s04-perf-gate.sh`) with Fast Path isolation, circuit breaker, backpressure, TTL caching, and zero aggressive polling.
  - Security hardening (`src/serve.rs`): constant-time API auth, canonical origin/CORS allowlist, body size cap, path traversal guard, secret redaction, and fail-closed defaults.
- **LIA Obsidian Zero-CDN Web UI (`92058ff`, `b790147`, `6d0a84d`):**
  - 3-layer design system refactor (`docs/DESIGN_SYSTEM.md`) with 100% offline autonomy (zero external CDNs), minimalist initial screen, ambient halo, progressive disclosure, approval modals, and accessibility fixes.
- **S06 Clean Refactor & Auditable Documentation:**
  - Replaced local `file:///` links in `docs/LIA_WEB_UI_LIFECYCLE.md` and `docs/LIA_F3_1_RELEASE_ENGINEERING.md` with portable relative paths and updated stale architecture statements.
  - Reconciled root `DESIGN.md` as a canonical pointer to `docs/DESIGN_SYSTEM.md` (eliminating v1/v2 spec drift).
  - Updated `README.md` with LIA Local AI overview and documentation index.
  - Added `docs/ARCHITECTURE_AND_OPERATIONS.md`, `docs/GITOPS_GOVERNANCE.md`, and `CHANGELOG.md`.

## [0.30.0-lia.14128c8] - 2026-12-06 (PR #3)
- Merged `lia/obsidian-studio-ui` (`110a1cb`): Obsidian Studio redesign for Playground, Arena, and SVG app icon (`assets/lia-local-ai.svg`).

## [0.30.0-lia.30d69dc] - 2026-12-06 (PR #2)
- Merged `lia/native-distribution` (`39d3776`) including F3.1 lifecycle hardening (`aac0cb3`): native `lia-local-ai-core` distribution, zero-fallback launcher, GitHub Actions release workflow (`.github/workflows/lia-release.yaml`), and atomic bundle installer with SHA-256 rollback.

## [0.30.0-lia.f6b1301] - 2026-12-06 (PR #1)
- Merged `lia/web-ui-lifecycle` (`403da24`) including F2 workbench redesign (`d401bae`): idempotent Web UI launcher, 13-case synthetic lifecycle test suite, and connection recovery states.

## [0.30.0] - Upstream Base (`sigoden/aichat`)
- Forked from `sigoden/aichat` `main` at `82976d349ad97ac9aae0655ad631dace5e2a6385`.
