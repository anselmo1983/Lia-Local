# LIA Local AI — Architecture, Capabilities, Security & Operational Runbook

> **Canonical Source of Truth** for system architecture, protected capability registry, LIA OS federation contracts, security posture, F10.3 performance governance, and operational lifecycle.

## 1. System Architecture & Ecosystem Boundaries

LIA Local AI is a fork of [`sigoden/aichat`](https://github.com/sigoden/aichat) (`v0.30.0`, merge-base `82976d349ad97ac9aae0655ad631dace5e2a6385`) compiled as `lia-local-ai-core` with embedded Web UI assets (`assets/playground.html`, `assets/arena.html`) and launched via `scripts/lia-local-ai`.

**Canonical Ecosystem Principle (Integration by Contract, Zero Service Duplication):**
LIA Local AI **never** re-implements external LIA OS authorities internally. All federated capabilities communicate strictly via explicit HTTP/JSON-RPC contracts with fail-closed defaults:

| Authority | Node | Integration Contract | Implementation |
|---|---|---|---|
| **SystemOne** (Governance & Capability Discovery) | `CT112` | HTTP JSON (`/v1/federation/*`, `/v1/capabilities/*`, A2A validation, `DECISION_DENIED` preservation) | `src/federation/mod.rs` |
| **Memory / Knowledge** | `CT113` | Retrieval-first context fetch, scoped memorize/revoke, offline spooling & tombstones | `src/federation/mod.rs`, `src/knowledge/mod.rs` |
| **Research** | `CT114` | Governed federated context & research retrieval | `src/federation/mod.rs`, `src/knowledge/mod.rs` |
| **Hermes Agent** | `CT201` | Canonical Runs API (`submit`, `status`, `cancel`, `artifacts`) | `src/federation/mod.rs` (`HermesRunsClient`) |
| **Knowledge Vault** | `CT202` | Promotion verification, SHA-256 checksums, revalidation, dry-run cleanup | `src/knowledge/mod.rs` |
| **MCP Hub** | `CT220` | HTTP & stdio JSON-RPC tool discovery & execution (safe-tool allowlist + approval gate) | `src/federation/mod.rs` (`McpHubClient`) |

## 2. Protected Capability Registry (S01–S06)

All capabilities below are verified in code and automated tests (`57` Rust unit tests + `17` Python lifecycle/security tests + `S04_PERF_GATE` + Chromium E2E + R01–R15 physical GPU/RAM acceptance):

| Capability ID | Domain | Source Commit / PR | Implementation Path | Automated Verification |
|---|---|---|---|---|
| `CAP-UI-01` | Playground, Arena, Model Selector, Settings, Sessions, History, Responsive Zero-CDN UI | `6d0a84d` (PR #4), `110a1cb` (PR #3), `d401bae` (PR #1) | `assets/playground.html`, `assets/arena.html`, `docs/DESIGN_SYSTEM.md` | `node --check`, `scripts/s04-perf-gate.sh`, `scripts/test_lia_local_ai.py` |
| `CAP-RES-01` | Resource Control Center: Release GPU & RAM, Studio Mode, Resume AI, Telemetry, Admission Block | `bc4c207`, `1e092de`, `5bc03da` (PR #4) | `src/resources/mod.rs`, `src/serve.rs`, `src/cli.rs`, `src/repl/mod.rs` | `resources::tests::*` (5 unit tests) |
| `CAP-PROV-01` | Local Providers (Ollama, PolyStrata, llama.cpp, Model Gateway) & Dynamic Discovery | `82976d3`, `bc4c207`, `1e092de` | `src/client/`, `src/resources/mod.rs`, `src/serve.rs` | `test_default_fabric_urls_match_unified_runtime`, `test_01_10_12` |
| `CAP-FED-01` | Cognitive Federation (CT112/CT113/CT114/CT201/CT202/CT220), Spool, Revoke, MCP Hub, Hermes | `883d907`, `2b2f3f8`, `5c3720d`, `24976d4`, `b9242e8`, `6b86436` (PR #4) | `src/federation/mod.rs`, `src/serve.rs`, `src/repl/mod.rs` | `federation::tests::*` (14 unit tests) |
| `CAP-KNOW-01` | Federated Knowledge Lifecycle (F10.2): Retrieval-First, Curation, Vault Checksums, Revalidate, Dry-Run Cleanup | `f061a48`, `b9242e8` (PR #4) | `src/knowledge/mod.rs`, `src/serve.rs`, `src/cli.rs` | `knowledge::tests::*` (4 unit tests) |
| `CAP-PERF-01` | Performance Governance (F10.3): Fast Path, Circuit Breaker, Backpressure, TTL Cache, Zero Autoload | `3b461ed`, `82cf03c`, `9d79a46` (PR #4) | `src/perf/mod.rs`, `src/serve.rs`, `scripts/s04-perf-gate.sh` | `perf::tests::*` (5 unit tests), `./scripts/s04-perf-gate.sh` |
| `CAP-SEC-01` | Security: Constant-Time Auth, Origin/CORS Allowlist, Body Cap, Path Traversal Guard, Secret Redaction, Fail-Closed | `2b2f3f8`, `aa0a961`, `9d79a46`, `5bc03da` (PR #4) | `src/serve.rs`, `src/federation/mod.rs`, `src/resources/mod.rs` | `serve::tests::*` (6 unit tests), `test_13..17` |
| `CAP-OPS-01` | CLI/REPL/Web UI/API Parity, Atomic Install, Upgrade, SHA-256 Rollback, Zero Fallback | `403da24` (PR #1), `39d3776` (PR #2) | `scripts/lia-local-ai`, `scripts/build-release.sh`, `scripts/install-lia-local-ai.sh` | `scripts/test_lia_local_ai.py` (17 tests) |

## 3. Security Posture
- **Authentication & Authorization:** Protected `/v1/*` routes (`sessions`, `federation`, `resources`, `capabilities`, `knowledge`, `performance`, `rags`, `roles`) enforce constant-time session token verification (`test_constant_time_eq`).
- **Session Token Injection Hardening (S05.1 Regression Fix):** `src/serve.rs::inject_playground_session_token()` injects the runtime token strictly into `<meta name="lia-session-token" content="...">` using `replacen(..., 1)` instead of global `str::replace`, and `assets/playground.html::getSessionHeaders()` validates `!token.startsWith("__LIA_SESSION_")`. Previously, global `str::replace` substituted the token into the JS inequality guard (`token !== "<token>"`), causing every protected Web UI API request to return `401 Unauthorized`. Guarded permanently by `serve::tests::test_playground_session_token_injection_preserves_js_guard`.
- **CORS & Origin Hardening:** Canonical origins (`https://lia-local.home`, loopback, hardened Tailscale `18443`) validated via `is_allowed_origin`.
- **Fail-Closed Guarantees:** Corrupted resource state files, unknown skills without explicit approval, non-read-only MCP tools without approval, and path-traversal session names fail closed.
- **Secret Redaction & Hygiene:** `redact_secrets` strips bearer tokens, API keys, and credentials before spooling or logging. No `federation.env`, SSH keys, tokens, or private session dumps may ever be committed.
- **Local-Only Mode:** `CognitiveMode::LocalOnly` guarantees zero outbound federated calls and zero cloud bytes.

## 4. Performance Governance (F10.3)
- **Fast Path Isolation:** Direct local inference sets `X-Lia-Execution-Path` and bypasses mandatory federated calls (`fast_path_federated_calls == 0`).
- **Zero Aggressive Polling & Zero Autoload:** `scripts/s04-perf-gate.sh` blocks `setInterval(` in `assets/playground.html` and verifies `loadCatalog()` does not trigger federated/GPU calls or model loading.
- **Budget Thresholds (enforced by `scripts/s04-perf-gate.sh --metrics <file>`):**
  - TPS loss `<= 3.0%`
  - Warm TTFT overhead `<= 100.0 ms`
  - Idle client RAM overhead `<= 10.0%`
  - Mandatory Fast Path federated calls `== 0`
  - Unwanted model loads `== 0`
  - Critical regressions `== 0`
- **Cold vs Warm TTFT Baseline (`lia:hermes4-local`, RTX 5060 Ti):**
  - **Cold TTFT:** `~24,296 ms` (loading model weights into VRAM after idle unload `idle_unload_seconds=300`; not API/Caddy/federation overhead).
  - **Warm TTFT:** `75.3 ms` (Model Gateway direct), `97.6 ms` (LIA Local API), `84.3 ms` (HTTPS Caddy canonical) — `9–22 ms` overhead, well below the `100 ms` budget.
  - **Decode Throughput:** `43.8–43.9 tok/s` across Gateway, Local API, and HTTPS Caddy (`0.0%` TPS loss).
  - **Federation Context Latency:** `0 ms` on Local Fast Path; `4–9 ms` for CT112 memory/hybrid/systemone.

## 5. Session Persistence, Cognitive Modes & Federation Contracts (S05.1 / S06.1)

### 5.1 Durable Session Persistence
- **Canonical Store:** Atomic YAML writes (`tmp` + `0600` + `fs::rename`) under `$AICHAT_CONFIG_DIR/sessions/` with per-session file locks (`SessionFileLock`) and optimistic concurrency (`ETag` / `expected_version` -> `409 Conflict`).
- **Persisted Metadata:** `model` (resolving `"default"` to concrete model ID), `temperature`, `top_p`, `role`, `local_only`, `cognitive_mode`, `rag`, and full `messages` transcript.
- **Web UI Durability:** Serialized save queue (`_saveChain`), visible `Saving… / ✓ Saved / ✕ Save failed` indicator + `Retry save` + `localStorage` recovery draft, partial transcript preservation on stream abort, auto-restore of last active session on reload/reopen, and full CLI ↔ Web parity.

### 5.2 Cognitive Modes Matrix
| Mode | Authority | Behavior & Fallback |
|---|---|---|
| `local` | None (Fast Path) | Zero federated calls; local persistence & local inference. |
| `local-rag` | Local RAG index (`/v1/rags/search`) | Injects retrieved chunks with `local-rag:<name>` provenance; explicit fallback to `local` if no RAG selected. |
| `memory` | `CT112 -> CT113` | Semantic memory + graph context; explicit fallback to `local` if offline. |
| `research` | `CT112 -> CT114` | Tavily web search with source URLs; controlled timeout; explicit fallback if offline. |
| `systemone` | `CT112` (`/agent/decision/systemone_v1`) | Incorporates authorized decisions (`HTTP 200`); strictly respects `HTTP 403 local_only` (`DECISION_DENIED`) without bypass, surfacing explicit fallback chip. |
| `hybrid` | `CT112` (`/agent/hybrid/context`) | Selective routing; skips trivial greetings to preserve Fast Path. |

### 5.3 Federation Discovery vs Execution & Resource Controller Boundary
- **Authority States:** `/v1/federation/status` reports per-authority states (`NOT_CONFIGURED`, `NOT_CHECKED`, `CONNECTING`, `ONLINE`, `DEGRADED`, `OFFLINE`, `UNAUTHORIZED`, `LOCAL_ONLY`) for CT112, CT113, CT114, CT201, CT202, and CT220.
- **Proven Execution Evidence (S06.1 / S06.2):**
  - `CT112`: Discovery (`27` PROVEN capabilities, `5` skills) + Execution (`lia_core_health` -> `HTTP 200`, `68–70 ms`). `/agent/decision/systemone_v1` returns `HTTP 403 local_only` under canonical CT112 policy (`SYSTEMONE_SECURITY=PASS`, `SYSTEMONE_REAL_AUTHORIZED_EXECUTION=HOLD_POLICY`).
  - `CT220 MCP Hub`: Discovery (`149` tools, `32` read-only safe) + Safe Execution (`approval_list` -> `HTTP 200`) + Fail-Closed Guard (non-read-only tool -> `HTTP 428 APPROVAL_REQUIRED`).
  - `CT201 Hermes`: Health (`hermes-agent 0.23.6`) + Full Runs Lifecycle (`POST /v1/capabilities/jobs/submit` `run_59060cd7727e4e98a727b3f03207f981` -> `status=started` -> polled to terminal `status=completed`, `25,048` tokens, output redacted via `redact_secrets`).
- **Canonical Resource Authority (`lia-fabric-resources/1`, S06.2):**
  - `lia-model-gateway.service` (Unified Runtime Fabric, `/srv/lia-ai/benchmarks/unified-runtime-integration/fabric-production-OGvSaQ/resource_contract.py`) is the single canonical authority for GPU/RAM residency, unloading, and Studio reservations across LIA Local, LIA Studio, Hermes, and all gateway clients.
  - Endpoints (Bearer-authenticated via `~/.config/lia/llama-api-key`): `GET /v1/resources`, `POST /v1/resources/release`, `POST /v1/resources/reserve`, `POST /v1/resources/resume`.
  - Every unload separates `REQUEST_ACCEPTED` → `UNLOAD_EXECUTED` → `RESOURCE_RELEASE_VERIFIED` with physical VRAM/RAM observation; active streams return `HTTP 409 BUSY (ACTIVE_REQUEST)` and never report `unloaded`.
  - **S06.1 False-Positive Postmortem & Prevention:** Prior to S06.2, `src/resources/mod.rs::unload_llama()` ran `systemctl --user stop lia-local-llm.service` (which exited `0` as a no-op while Fabric's child `llama-server` held 9.6 GiB VRAM) and falsely reported `llama.cpp: unloaded`. Fixed permanently by delegating all resource operations in `src/resources/mod.rs` to Fabric `lia-fabric-resources/1` (`test_fabric_resource_delegation_contract`) and verifying `llama.cpp` `/health` offline in standalone fallback mode.
  - **Physical Verification Evidence (S06.2, RTX 5060 Ti):**
    - `R01` Ollama (`Dolphin3.0-Llama3.1-8B-GGUF:Q4_K_M`): `6114 -> 925 MiB` (**5,189 MiB VRAM**, **257 MiB RAM** released).
    - `R02` llama.cpp (`hermes4-local`): `10586 -> 917 MiB` (**9,669 MiB VRAM**, **842 MiB RAM** released).
    - `R03` PolyStrata (`qwen36-35b-poly-q2`): `13510 -> 918 MiB` (**12,592 MiB VRAM**, **862 MiB RAM** released).
    - `R05–R15`: Global `FABRIC_STUDIO_RESERVED` (`HTTP 503`) across external/direct clients, `RESERVATION_OWNERSHIP_MISMATCH` (`HTTP 409`), `Resume AI` with `model_loaded: false`, `BUSY` (`HTTP 409`) during active stream, concurrent & idempotent releases, external GPU process preservation, and LIA Studio `fabric_health() == IDLE` consistency.

## 6. Operational Runbook, Troubleshooting & ADRs

### 6.1 Install, Upgrade, Rollback
See [`docs/LIA_F3_1_RELEASE_ENGINEERING.md`](LIA_F3_1_RELEASE_ENGINEERING.md) and [`docs/LIA_WEB_UI_LIFECYCLE.md`](LIA_WEB_UI_LIFECYCLE.md) for detailed commands:
- **Reproducible Build:** `./scripts/build-release.sh` (uses `cargo build --release --locked`, outputs `dist/lia-local-ai-<ver>-linux-x86_64.tar.gz` + `.sha256`).
- **Isolated Validation:** `./scripts/install-lia-local-ai.sh --dry-run --bundle dist/<tarball>`
- **Atomic Upgrade (controlled promotion only, never while LIA Studio renders):** `./scripts/install-lia-local-ai.sh --update --bundle <tarball>`
- **Instant Git-Independent Rollback:** `./scripts/install-lia-local-ai.sh --rollback`

### 6.2 Troubleshooting Quick Reference
- **401 on `/v1/sessions` or `/v1/federation/*`:** Confirm `<meta name="lia-session-token">` is populated and `getSessionHeaders()` attaches `x-lia-session-token`; verify `journalctl --user -u lia-local-ai.service`.
- **High first-turn latency (~24s):** Check `GET /v1/resources/status` (`resident_models`). Cold VRAM load after `300s` idle takes ~24s; warm TTFT is `<100ms`.
- **`DECISION_DENIED` in SystemOne mode:** Expected when CT112 enforces `local_only` (HTTP 403) on `/agent/decision/systemone_v1`; governance is intentionally preserved without bypass.
- **Sessions not saving / `Save failed`:** Check write permissions on `$AICHAT_CONFIG_DIR/sessions/` (`0700`) and use the `Retry save` button once disk permissions are restored.

### 6.3 Key Architectural Decision Records (ADRs)
- **ADR-001 (Zero-CDN Embedded Web UI):** Embed `assets/playground.html` and `assets/arena.html` directly in `lia-local-ai-core` for 100% offline autonomy.
- **ADR-002 (Atomic YAML Sessions + Optimistic Locking):** Reuse native `aichat` YAML session format with `tmp+rename` atomic writes, `SessionFileLock`, and `ETag`/`409` concurrency rather than introducing a separate database, preserving CLI ↔ Web parity.
- **ADR-003 (Scoped Meta-Tag Token Injection):** Replace only `content="__LIA_SESSION_TOKEN__"` via `replacen(..., 1)` so JS guards in the same HTML template can never be corrupted.
- **ADR-004 (F10.3 Lazy Discovery & Fast Path Isolation):** Keep startup free of eager federation/GPU/MCP calls and never block local inference on PVE availability.
- **ADR-005 (Single Canonical Resource Authority via Fabric `lia-fabric-resources/1`):** Delegate all GPU/RAM unload, Studio Mode reservation, and Resume AI calls from LIA Local to `lia-model-gateway.service` instead of running a second competing controller, guaranteeing global isolation across LIA Local, LIA Studio, Hermes, and external clients with physical VRAM/RAM verification.

## 7. Upstream Compatibility (`sigoden/aichat`)
- **Merge-Base:** `82976d349ad97ac9aae0655ad631dace5e2a6385` (`v0.30.0`).
- **Upstream Delta at S06:** `0` commits ahead on `upstream/main`.
- **Classification Policy:** Future upstream syncs must classify commits into `UPSTREAM_COMPATIBLE`, `UPSTREAM_SECURITY_FIX_REQUIRED`, `UPSTREAM_ADOPTION_OPTIONAL`, `UPSTREAM_BREAKING_CHANGE`, or `LIA_CANONICAL_EXTENSION` before rebasing in a dedicated branch. Never blindly overwrite LIA modules (`src/federation/`, `src/resources/`, `src/knowledge/`, `src/perf/`, `assets/playground.html`, `assets/arena.html`, `scripts/lia-local-ai*`).
