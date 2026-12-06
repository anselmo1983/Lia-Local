# LIA Local AI — Native Distribution & Release Engineering

## Mandatory Binary Contract
- `/usr/bin/aichat`: untouched upstream binary managed by Pacman.
- `~/.local/bin/lia-local-ai-core`: compiled Rust binary built from this fork (preserving `name = "aichat"` in `Cargo.toml`, zero Rust drift, embedding our custom `assets/playground.html` and `assets/arena.html`).
- `~/.local/bin/lia-local-ai`: official launcher resolving **exclusively** `lia-local-ai-core` (**zero silent fallback** to `/usr/bin/aichat`).
- `lia-local-ai --version`: prints unambiguous distribution identity (`lia-local-ai <LIA_VERSION> (upstream <UPSTREAM_VERSION>, commit <GIT_COMMIT>, core: <path>)`).

## Release Workflow (Separation of Concerns)
- **Upstream sync:** `main` / upstream mirror (never auto-installs on Omarchy).
- **Development:** feature branches (`lia/*`).
- **Release build (Linux x86_64):** [.github/workflows/lia-release.yaml](file:///home/afcertus/Projects/aichat/.github/workflows/lia-release.yaml) runs ONLY on explicit `v*-lia.*` tags or manual `workflow_dispatch`. Executes `bash -n`, `python3 scripts/test_lia_local_ai.py`, `cargo test --locked`, then [scripts/build-release.sh](file:///home/afcertus/Projects/aichat/scripts/build-release.sh) producing `lia-local-ai-<ver>-linux-x86_64.tar.gz` + `.sha256` with preserved `LICENSE-MIT` & `LICENSE-APACHE`.
- **Zero auto-install on merge:** merges never touch the Omarchy host.

## User-Space Installation, Update & Rollback (Zero `sudo`)
> **HOLD:** Do NOT build or install on Omarchy while LIA Studio is rendering.

1. **Inspect current state (read-only):**
   ```bash
   ./scripts/install-lia-local-ai.sh --status
   ```
2. **Dry-run & Atomic Install / Update from Release Tarball:**
   ```bash
   ./scripts/install-lia-local-ai.sh --dry-run --bundle lia-local-ai-<ver>-linux-x86_64.tar.gz
   ./scripts/install-lia-local-ai.sh --install --bundle lia-local-ai-<ver>-linux-x86_64.tar.gz
   # For subsequent upgrades:
   ./scripts/install-lia-local-ai.sh --update --bundle lia-local-ai-<new-ver>-linux-x86_64.tar.gz
   ```
   - Installs strictly under `~/.local/bin/`, `~/.local/share/applications/lia-local-ai.desktop`, `~/.local/share/icons/hicolor/scalable/apps/lia-local-ai.svg`, and `~/.local/share/licenses/lia-local-ai/`.
   - Preserves `/usr/bin/aichat`, `~/.config/lia*`, sessions, models, and credentials untouched. Immune to Pacman upgrades of `aichat`.
3. **Git-Independent Rollback:**
   ```bash
   ./scripts/install-lia-local-ai.sh --rollback
   ```
   Verifies `backup.sha256` and atomically restores the previous `lia-local-ai`, `lia-local-ai-core`, metadata, `.desktop`, and `.svg`.

## Native Omarchy Integration
- **App Menu:** [scripts/lia-local-ai.desktop](file:///home/afcertus/Projects/aichat/scripts/lia-local-ai.desktop) + [assets/lia-local-ai.svg](file:///home/afcertus/Projects/aichat/assets/lia-local-ai.svg) -> launches `lia-local-ai --web` via `omarchy-launch-or-focus-webapp` (dedicated window, focuses existing window, zero extra daemons).
- **Optional Hyprland Binding (non-overwriting):** verify unused (`grep -R "SUPER SHIFT, L" ~/.config/hypr/`) before adding:
  ```ini
  bindd = SUPER SHIFT, L, LIA Local AI, exec, lia-local-ai --web
  ```

## Homologation Checklist (Execute Only After Omarchy Render Completes)
1. `/usr/bin/aichat --version` runs original Pacman binary.
2. `lia-local-ai --version` prints LIA version, upstream version, commit, and `~/.local/bin/lia-local-ai-core`.
3. `lia-local-ai --web` serves the custom Web UI matching the release commit, with zero automatic model loading / inference.
4. Gateway (`192.168.18.250:11440`) and key auth (`~/.config/lia/llama-api-key`) pass untouched.
5. `./scripts/install-lia-local-ai.sh --rollback` restores the previous version cleanly (SHA-256 verified).
6. Pacman upgrade of `aichat` only touches `/usr/bin/aichat`, leaving `~/.local/bin/lia-local-ai*` intact.
