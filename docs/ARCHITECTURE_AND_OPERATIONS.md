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

All capabilities below are verified in code and automated tests (`55` Rust unit tests + `17` Python lifecycle/security tests + `S04_PERF_GATE`):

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
- **Authentication & Authorization:** Protected `/v1/*` routes (`sessions`, `federation`, `resources`, `capabilities`, `knowledge`, `performance`, `rags`, `roles`) enforce constant-time API key verification (`test_constant_time_eq`).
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

## 5. Operational Runbook (Install, Upgrade, Rollback)
See [`docs/LIA_F3_1_RELEASE_ENGINEERING.md`](LIA_F3_1_RELEASE_ENGINEERING.md) and [`docs/LIA_WEB_UI_LIFECYCLE.md`](LIA_WEB_UI_LIFECYCLE.md) for detailed commands:
- **Reproducible Build:** `./scripts/build-release.sh` (uses `cargo build --release --locked`, outputs `dist/lia-local-ai-<ver>-linux-x86_64.tar.gz` + `.sha256`).
- **Isolated Validation:** `./scripts/install-lia-local-ai.sh --dry-run --bundle dist/<tarball>`
- **Atomic Upgrade (controlled promotion only, never while LIA Studio renders):** `./scripts/install-lia-local-ai.sh --update --bundle <tarball>`
- **Instant Git-Independent Rollback:** `./scripts/install-lia-local-ai.sh --rollback`

## 6. Upstream Compatibility (`sigoden/aichat`)
- **Merge-Base:** `82976d349ad97ac9aae0655ad631dace5e2a6385` (`v0.30.0`).
- **Upstream Delta at S06:** `0` commits ahead on `upstream/main`.
- **Classification Policy:** Future upstream syncs must classify commits into `UPSTREAM_COMPATIBLE`, `UPSTREAM_SECURITY_FIX_REQUIRED`, `UPSTREAM_ADOPTION_OPTIONAL`, `UPSTREAM_BREAKING_CHANGE`, or `LIA_CANONICAL_EXTENSION` before rebasing in a dedicated branch. Never blindly overwrite LIA modules (`src/federation/`, `src/resources/`, `src/knowledge/`, `src/perf/`, `assets/playground.html`, `assets/arena.html`, `scripts/lia-local-ai*`).
