#!/usr/bin/env bash
# LIA Local AI — plug-and-play verification. Read-only; never loads a model.
set -uo pipefail
BIN_DIR="${LIA_INSTALL_BIN_DIR:-$HOME/.local/bin}"
CONFIG_FILE="${AICHAT_CONFIG_FILE:-$HOME/.config/lia-local-ai/aichat/config.yaml}"
PORT="${LIA_VERIFY_PORT:-18080}"
fail=0
check() { if eval "$2"; then echo "OK   $1"; else echo "FAIL $1"; fail=1; fi; }
check "launcher executavel ($BIN_DIR/lia-local-ai)" '[[ -x "$BIN_DIR/lia-local-ai" ]]'
check "core executavel ($BIN_DIR/lia-local-ai-core)" '[[ -x "$BIN_DIR/lia-local-ai-core" ]]'
if [[ -x "$BIN_DIR/lia-local-ai" ]]; then echo "     versao: $("$BIN_DIR/lia-local-ai" --version 2>/dev/null || echo desconhecida)"; fi
if [[ -f "$CONFIG_FILE" ]]; then echo "OK   config presente ($CONFIG_FILE)"; else echo "WARN config ausente ($CONFIG_FILE) — copie config.local.example.yaml e ajuste"; fi
code="$(curl -s -o /dev/null -w '%{http_code}' --max-time 3 "http://127.0.0.1:${PORT}/" 2>/dev/null || echo 000)"
if [[ "$code" != "000" ]]; then echo "OK   servidor responde em 127.0.0.1:${PORT} (HTTP $code)"; else echo "WARN servidor nao responde em 127.0.0.1:${PORT} (suba com systemctl --user start lia-local-ai)"; fi
exit "$fail"
