# LIA Local AI — F3.1 Release Engineering & Omarchy Integration

## Native Omarchy Integration (Gate 4)
- **Terminal:** `lia-local-ai --serve` (foreground), `lia-local-ai --web` (detached), `lia-local-ai --serve --no-browser` (headless/automation).
- **App Menu (Walker / XDG):** [scripts/lia-local-ai.desktop](file:///home/afcertus/Projects/aichat/scripts/lia-local-ai.desktop) runs `Exec=lia-local-ai --web`, invoking `omarchy-launch-or-focus-webapp "LIA Local AI" <url>` so launching again focuses the existing dedicated window instead of opening duplicate tabs.
- **Optional Hyprland Keybinding (non-overwriting):** Add to `~/.config/hypr/bindings.conf` only after verifying the combo is unused (`grep -R "SUPER SHIFT, L" ~/.config/hypr/`):
  ```ini
  bindd = SUPER SHIFT, L, LIA Local AI, exec, lia-local-ai --web
  ```

## Atomic Installation & Git-Independent Rollback (Gate 5)
> **HOLD:** Do NOT run `--install` on Omarchy until the active LIA Studio render is confirmed complete.

1. **Inspect current state (read-only):**
   ```bash
   ./scripts/install-lia-local-ai.sh --status
   ./scripts/install-lia-local-ai.sh --dry-run
   ```
2. **Atomic install (when HOLD is lifted):**
   ```bash
   ./scripts/install-lia-local-ai.sh --install
   ```
   - Preserves `/usr/bin/aichat` and `~/.config/lia*` untouched.
   - Backs up original `~/.local/bin/lia-local-ai` with `SHA-256` manifest under `~/.local/state/lia-local-ai/backups/<timestamp>/`.
3. **Git-independent rollback:**
   ```bash
   ./scripts/install-lia-local-ai.sh --rollback
   ```
   Restores the verified original launcher and removes/restores `.desktop` without requiring Git.

## Next Gate: F3.2 — Real Native Web UI Acceptance
Execute **only after** Omarchy render completion & `--install`:
1. Confirm `lia-local-ai --version` and interactive REPL passthrough.
2. Run `lia-local-ai --web` from terminal -> verify dedicated Omarchy Web App window opens to `http://127.0.0.1:18080/playground` with 13 configured models and zero auto-loaded weights.
3. Re-run `lia-local-ai --web` (and launch from app menu) -> verify existing server is reused (no duplicate PID) and existing window is focused (no duplicate tab).
4. Verify single controlled prompt stream + cancellation + graceful shutdown without interfering with `lia-model-gateway.service`.
5. Run `./scripts/install-lia-local-ai.sh --rollback` once to prove reversibility, then re-install.
