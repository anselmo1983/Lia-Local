# LIA Local AI — Automatic Web UI Lifecycle

## Overview
`scripts/lia-local-ai` provides idempotent, native-first Web UI lifecycle management on top of `lia-local-ai-core --serve` with **100% CLI/REPL passthrough compatibility** and zero silent fallback to `/usr/bin/aichat`.

## Architecture Decision (Launcher + Embedded Core)
- **Chosen:** Dedicated launcher ([`scripts/lia-local-ai`](../scripts/lia-local-ai)) + compiled fork binary (`lia-local-ai-core`) with embedded Web UI assets ([`assets/playground.html`](../assets/playground.html), [`assets/arena.html`](../assets/arena.html)) and discreet connection/recovery banner.
- **Why:** Isolates LIA Local AI from Pacman-managed `/usr/bin/aichat`, integrates natively with Omarchy's `omarchy-launch-or-focus-webapp` (dedicated window + focus reuse), and keeps original CLI/REPL invocations as a direct `exec`.

## CLI Contract

| Command | Behavior |
|---|---|
| `lia-local-ai [args...]` | Original interactive AIChat CLI / REPL (`exec` passthrough, zero overhead). |
| `lia-local-ai --serve [ADDR]` | Idempotently reuses a verified running server on `ADDR` (default `127.0.0.1:18080`) or starts one in foreground, waits for real HTTP identity readiness, opens the Web UI once, and cleans up gracefully on `SIGINT`/`SIGTERM`. |
| `lia-local-ai --serve [ADDR] --no-browser` | Same lifecycle management without opening a browser. |
| `lia-local-ai --web [ADDR]` | Opens the Web UI, starting a detached background server first if none is running, and returns control to the shell. |

## Browser / Web App Launch Order (Native First)
1. `omarchy-launch-or-focus-webapp "LIA Local AI" <url>` (dedicated `--app` window + focuses existing window)
2. `omarchy-launch-webapp <url>`
3. `omarchy-launch-browser <url>`
4. `xdg-open <url>` (Linux)
5. `open <url>` (macOS)
6. `cmd.exe /c start "" <url>` (Windows / WSL)

Automatically skips browser launch in headless (`DISPLAY`/`WAYLAND_DISPLAY` unset on Linux), SSH without display, or CI (`CI` set) environments, printing the verified URL instead.

## Lifecycle & Security Guarantees
- **Atomic Startup Serialization:** `flock` on `${XDG_RUNTIME_DIR:-/tmp}/lia-local-ai-<uid>/serve-<host>_<port>.lock` (`0700`) prevents duplicate servers under simultaneous invocations.
- **Identity Verification (Zero Model Loading):** Readiness verifies `GET /playground` signature + `GET /v1/models` JSON `data` array (`--noproxy '*'`). Never triggers inference or loads model weights.
- **Foreign Port Protection:** If another service occupies the port, the launcher refuses to terminate it or open the URL and exits non-zero.
- **Strict Validation:** Rejects non-`host:port` values, shell metacharacters, query strings, and tokens in URLs.

## Running Tests (Isolated / Synthetic)
```bash
python3 scripts/test_lia_local_ai.py
```

## Installation (Only After Omarchy Render Completes)
Do **not** replace `~/.local/bin/lia-local-ai` while LIA Studio is rendering. When safe:
```bash
cp ~/.local/bin/lia-local-ai ~/.local/bin/lia-local-ai.bak
install -m 700 scripts/lia-local-ai ~/.local/bin/lia-local-ai
```

## Rollback
- **Installed Bundle (recommended, Git-independent):** `./scripts/install-lia-local-ai.sh --rollback` (SHA-256 verified atomic restore).
- **Repository:** See [`docs/GITOPS_GOVERNANCE.md`](GITOPS_GOVERNANCE.md) for recovery by Git SHA and bundle backup.
