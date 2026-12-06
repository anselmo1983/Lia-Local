#!/usr/bin/env bash
# LIA Local AI — Atomic, Verifiable, Git-Independent Installer & Rollback (F3.1 Gate 5)
# Preserves original /usr/bin/aichat binary and all ~/.config/lia* configs untouched.

set -Eeuo pipefail
umask 077

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
SRC_LAUNCHER="${SCRIPT_DIR}/lia-local-ai"
SRC_DESKTOP="${SCRIPT_DIR}/lia-local-ai.desktop"

BIN_DIR="${LIA_INSTALL_BIN_DIR:-$HOME/.local/bin}"
APPS_DIR="${LIA_INSTALL_APPS_DIR:-$HOME/.local/share/applications}"
STATE_DIR="${LIA_INSTALL_STATE_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/lia-local-ai}"
BACKUPS_DIR="${STATE_DIR}/backups"

DST_LAUNCHER="${BIN_DIR}/lia-local-ai"
DST_DESKTOP="${APPS_DIR}/lia-local-ai.desktop"

usage() {
  cat <<'EOF'
Usage: install-lia-local-ai.sh [--status | --dry-run | --install | --rollback [BACKUP_DIR]]

Commands:
  --status                 Read-only report of versions, paths, SHA-256 hashes, and latest backup.
  --dry-run                Preview atomic installation plan and artifact hashes without writing.
  --install                Create verified backup, atomically install launcher & desktop entry.
  --rollback [BACKUP_DIR]  Restore latest (or named) backup independently of Git and verify SHA-256.
EOF
}

sha256_of() {
  local f="$1"
  if [[ -f "$f" ]]; then
    sha256sum "$f" | awk '{ print $1 }'
  else
    printf 'absent\n'
  fi
}

cmd_status() {
  local aichat_ver="not-found"
  if command -v aichat >/dev/null 2>&1; then
    aichat_ver="$(aichat --version 2>/dev/null || echo unknown)"
  fi
  local latest_backup="none"
  if [[ -d "$BACKUPS_DIR" ]]; then
    latest_backup="$(ls -1dt "${BACKUPS_DIR}"/* 2>/dev/null | head -n 1 || echo none)"
  fi

  printf 'AIChat binary version : %s\n' "$aichat_ver"
  printf 'Repo launcher SHA-256 : %s (%s)\n' "$(sha256_of "$SRC_LAUNCHER")" "$SRC_LAUNCHER"
  printf 'Installed launcher    : %s (%s)\n' "$(sha256_of "$DST_LAUNCHER")" "$DST_LAUNCHER"
  printf 'Repo desktop SHA-256  : %s (%s)\n' "$(sha256_of "$SRC_DESKTOP")" "$SRC_DESKTOP"
  printf 'Installed desktop     : %s (%s)\n' "$(sha256_of "$DST_DESKTOP")" "$DST_DESKTOP"
  printf 'Latest backup         : %s\n' "$latest_backup"
}

cmd_dry_run() {
  printf '[dry-run] Would back up existing files (if present) to: %s/<timestamp>/\n' "$BACKUPS_DIR"
  printf '[dry-run] Would atomically install %s -> %s (mode 0700, sha256=%s)\n' \
    "$SRC_LAUNCHER" "$DST_LAUNCHER" "$(sha256_of "$SRC_LAUNCHER")"
  printf '[dry-run] Would atomically install %s -> %s (mode 0644, sha256=%s)\n' \
    "$SRC_DESKTOP" "$DST_DESKTOP" "$(sha256_of "$SRC_DESKTOP")"
  printf '[dry-run] Original /usr/bin/aichat and ~/.config/lia* remain untouched.\n'
}

cmd_install() {
  [[ -f "$SRC_LAUNCHER" ]] || { printf 'Missing source launcher: %s\n' "$SRC_LAUNCHER" >&2; exit 1; }
  [[ -f "$SRC_DESKTOP" ]] || { printf 'Missing source desktop entry: %s\n' "$SRC_DESKTOP" >&2; exit 1; }

  mkdir -p "$BIN_DIR" "$APPS_DIR" "$BACKUPS_DIR"

  local ts backup_dir
  ts="$(date +%Y%m%dT%H%M%S)-$$"
  backup_dir="${BACKUPS_DIR}/${ts}"
  mkdir -p "$backup_dir"
  chmod 700 "$backup_dir"

  local manifest="${backup_dir}/manifest.env"
  {
    printf 'timestamp=%s\n' "$ts"
    printf 'launcher_existed=%s\n' "$([[ -f "$DST_LAUNCHER" ]] && echo 1 || echo 0)"
    printf 'desktop_existed=%s\n' "$([[ -f "$DST_DESKTOP" ]] && echo 1 || echo 0)"
    printf 'prev_launcher_sha256=%s\n' "$(sha256_of "$DST_LAUNCHER")"
    printf 'prev_desktop_sha256=%s\n' "$(sha256_of "$DST_DESKTOP")"
    printf 'new_launcher_sha256=%s\n' "$(sha256_of "$SRC_LAUNCHER")"
    printf 'new_desktop_sha256=%s\n' "$(sha256_of "$SRC_DESKTOP")"
  } > "$manifest"

  if [[ -f "$DST_LAUNCHER" ]]; then
    cp -p "$DST_LAUNCHER" "${backup_dir}/lia-local-ai.orig"
    sha256sum "${backup_dir}/lia-local-ai.orig" > "${backup_dir}/backup.sha256"
  fi
  if [[ -f "$DST_DESKTOP" ]]; then
    cp -p "$DST_DESKTOP" "${backup_dir}/lia-local-ai.desktop.orig"
    sha256sum "${backup_dir}/lia-local-ai.desktop.orig" >> "${backup_dir}/backup.sha256"
  fi

  # Atomic install via same-filesystem temp files + mv -f
  local tmp_launcher="${BIN_DIR}/.lia-local-ai.tmp.$$"
  install -m 0700 "$SRC_LAUNCHER" "$tmp_launcher"
  mv -f "$tmp_launcher" "$DST_LAUNCHER"

  local tmp_desktop="${APPS_DIR}/.lia-local-ai.desktop.tmp.$$"
  install -m 0644 "$SRC_DESKTOP" "$tmp_desktop"
  mv -f "$tmp_desktop" "$DST_DESKTOP"

  printf 'Installed LIA Local AI atomically.\n'
  printf 'Backup recorded at: %s\n' "$backup_dir"
  printf 'Launcher SHA-256  : %s\n' "$(sha256_of "$DST_LAUNCHER")"
  printf 'Desktop SHA-256   : %s\n' "$(sha256_of "$DST_DESKTOP")"
}

cmd_rollback() {
  local backup_dir="${1:-}"
  if [[ -z "$backup_dir" ]]; then
    backup_dir="$(ls -1dt "${BACKUPS_DIR}"/* 2>/dev/null | head -n 1 || true)"
  fi
  if [[ -z "$backup_dir" || ! -d "$backup_dir" || ! -f "${backup_dir}/manifest.env" ]]; then
    printf 'No valid backup found for rollback in %s\n' "$BACKUPS_DIR" >&2
    exit 1
  fi

  if [[ -f "${backup_dir}/backup.sha256" ]]; then
    sha256sum -c "${backup_dir}/backup.sha256" >/dev/null
  fi

  local launcher_existed=0 desktop_existed=0 prev_launcher_sha256="" prev_desktop_sha256="" k v
  while IFS='=' read -r k v; do
    case "$k" in
      launcher_existed) launcher_existed="$v" ;;
      desktop_existed) desktop_existed="$v" ;;
      prev_launcher_sha256) prev_launcher_sha256="$v" ;;
      prev_desktop_sha256) prev_desktop_sha256="$v" ;;
    esac
  done < "${backup_dir}/manifest.env"

  if [[ "$launcher_existed" == "1" ]]; then
    local tmp_l="${BIN_DIR}/.lia-local-ai.rollback.$$"
    cp -p "${backup_dir}/lia-local-ai.orig" "$tmp_l"
    mv -f "$tmp_l" "$DST_LAUNCHER"
    [[ "$(sha256_of "$DST_LAUNCHER")" == "$prev_launcher_sha256" ]]
  else
    rm -f "$DST_LAUNCHER"
  fi

  if [[ "$desktop_existed" == "1" ]]; then
    local tmp_d="${APPS_DIR}/.lia-local-ai.desktop.rollback.$$"
    cp -p "${backup_dir}/lia-local-ai.desktop.orig" "$tmp_d"
    mv -f "$tmp_d" "$DST_DESKTOP"
    [[ "$(sha256_of "$DST_DESKTOP")" == "$prev_desktop_sha256" ]]
  else
    rm -f "$DST_DESKTOP"
  fi

  printf 'Rollback completed and SHA-256 verified from: %s\n' "$backup_dir"
}

case "${1:-}" in
  --status) cmd_status ;;
  --dry-run) cmd_dry_run ;;
  --install) cmd_install ;;
  --rollback) cmd_rollback "${2:-}" ;;
  -h | --help | "") usage ;;
  *) printf 'Unknown option: %s\n' "$1" >&2; usage >&2; exit 2 ;;
esac
