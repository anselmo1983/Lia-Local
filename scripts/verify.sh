#!/usr/bin/env bash
# LIA Local AI — plug-and-play verification. Read-only; never loads a model.
# Exit 0 only if launcher+core are executable AND the server answers.
# Use --no-server for an offline install-only check (explicit opt-out).
set -uo pipefail
BIN_DIR="${LIA_INSTALL_BIN_DIR:-$HOME/.local/bin}"
CONFIG_FILE="${AICHAT_CONFIG_FILE:-$HOME/.config/lia-local-ai/aichat/config.yaml}"
PORT="${LIA_VERIFY_PORT:-18080}"
REQUIRE_SERVER=1
for arg in "$@"; do
  case "$arg" in
    --no-server) REQUIRE_SERVER=0 ;;
    -h|--help) echo "Uso: scripts/verify.sh [--no-server]  (env: LIA_VERIFY_PORT, LIA_INSTALL_BIN_DIR, AICHAT_CONFIG_FILE)"; exit 0 ;;
    *) echo "FAIL argumento desconhecido: $arg" >&2; exit 2 ;;
  esac
done
fail=0
check() { if eval "$2"; then echo "OK   $1"; else echo "FAIL $1"; fail=1; fi; }
check "launcher executavel ($BIN_DIR/lia-local-ai)" '[[ -x "$BIN_DIR/lia-local-ai" ]]'
check "core executavel ($BIN_DIR/lia-local-ai-core)" '[[ -x "$BIN_DIR/lia-local-ai-core" ]]'
if [[ -x "$BIN_DIR/lia-local-ai" ]]; then echo "     versao: $("$BIN_DIR/lia-local-ai" --version 2>/dev/null || echo desconhecida)"; fi
if [[ -f "$CONFIG_FILE" ]]; then echo "OK   config presente ($CONFIG_FILE)"; else echo "WARN config ausente ($CONFIG_FILE) — copie config.local.example.yaml e ajuste"; fi
if [[ "$REQUIRE_SERVER" -eq 1 ]]; then
  # curl -w prints 000 on connection failure AND exits nonzero; do not append
  # another 000 (that produced "000000" != "000" and a false OK).
  code="$(curl -s -o /dev/null -w '%{http_code}' --max-time 3 "http://127.0.0.1:${PORT}/" 2>/dev/null)" || code="000"
  [[ "$code" =~ ^[0-9]{3}$ ]] || code="000"
  if [[ "$code" != "000" ]]; then
    echo "OK   servidor responde em 127.0.0.1:${PORT} (HTTP $code)"
  else
    echo "FAIL servidor nao responde em 127.0.0.1:${PORT} (suba com systemctl --user start lia-local-ai)"
    fail=1
  fi
else
  echo "SKIP servidor nao verificado (--no-server)"
fi
exit "$fail"
