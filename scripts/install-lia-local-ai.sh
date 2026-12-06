#!/usr/bin/env bash
# LIA Local AI — User-Space Atomic Installer, Updater & Git-Independent Rollback
# Zero sudo required. Preserves Pacman's /usr/bin/aichat and all ~/.config/lia* files untouched.

set -Eeuo pipefail
umask 077

BIN_DIR="${LIA_INSTALL_BIN_DIR:-$HOME/.local/bin}"
APPS_DIR="${LIA_INSTALL_APPS_DIR:-$HOME/.local/share/applications}"
ICONS_DIR="${LIA_INSTALL_ICONS_DIR:-$HOME/.local/share/icons/hicolor/scalable/apps}"
LICENSES_DIR="${LIA_INSTALL_LICENSES_DIR:-$HOME/.local/share/licenses/lia-local-ai}"
STATE_DIR="${LIA_INSTALL_STATE_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/lia-local-ai}"
BACKUPS_DIR="${STATE_DIR}/backups"

DST_CORE="${BIN_DIR}/lia-local-ai-core"
DST_META="${BIN_DIR}/lia-local-ai-core.release.env"
DST_LAUNCHER="${BIN_DIR}/lia-local-ai"
DST_DESKTOP="${APPS_DIR}/lia-local-ai.desktop"
DST_ICON="${ICONS_DIR}/lia-local-ai.svg"

TEMP_EXTRACT_DIR=""
cleanup_tmp() {
  if [[ -n "$TEMP_EXTRACT_DIR" && -d "$TEMP_EXTRACT_DIR" ]]; then
    rm -rf "$TEMP_EXTRACT_DIR"
  fi
}
trap cleanup_tmp EXIT

usage() {
  cat <<'EOF'
Usage: install-lia-local-ai.sh <command> [options]

Commands:
  --status                       Read-only report of Pacman aichat vs installed LIA Local AI artifacts & hashes.
  --dry-run --bundle <DIR|TGZ>   Verify bundle SHA256SUMS and preview atomic install without writing.
  --install --bundle <DIR|TGZ>   Verify bundle, back up existing files with SHA-256, and install atomically.
  --update  --bundle <DIR|TGZ>   Alias for verified atomic upgrade from a release bundle.
  --rollback [BACKUP_DIR]        Restore latest (or named) backup independently of Git and verify SHA-256.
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

resolve_bundle_dir() {
  local input="$1"
  if [[ -d "$input" ]]; then
    printf '%s\n' "$(cd -- "$input" && pwd)"
    return 0
  elif [[ -f "$input" ]]; then
    TEMP_EXTRACT_DIR="$(mktemp -d "${TMPDIR:-/tmp}/lia-bundle-XXXXXX")"
    tar -C "$TEMP_EXTRACT_DIR" -xzf "$input"
    local inner
    inner="$(find "$TEMP_EXTRACT_DIR" -mindepth 1 -maxdepth 1 -type d | head -n 1)"
    if [[ -z "$inner" ]]; then
      printf 'Invalid release tarball (no top-level directory): %s\n' "$input" >&2
      exit 1
    fi
    printf '%s\n' "$inner"
    return 0
  else
    printf 'Bundle path not found: %s\n' "$input" >&2
    exit 1
  fi
}

verify_bundle() {
  local bdir="$1"
  local required=(
    "bin/lia-local-ai-core"
    "bin/lia-local-ai"
    "share/applications/lia-local-ai.desktop"
    "share/icons/hicolor/scalable/apps/lia-local-ai.svg"
    "licenses/LICENSE-MIT"
    "licenses/LICENSE-APACHE"
    "release.env"
    "SHA256SUMS"
  )
  local rel
  for rel in "${required[@]}"; do
    [[ -f "${bdir}/${rel}" ]] || { printf 'Bundle missing required artifact: %s\n' "$rel" >&2; exit 1; }
  done

  if ! (cd "$bdir" && sha256sum -c SHA256SUMS >/dev/null 2>&1); then
    printf 'Bundle checksum verification FAILED (SHA256SUMS mismatch in %s).\n' "$bdir" >&2
    exit 1
  fi
}

cmd_status() {
  local pacman_ver="not-installed"
  if [[ -x /usr/bin/aichat ]]; then
    pacman_ver="$(/usr/bin/aichat --version 2>/dev/null || echo unknown)"
  fi
  local lia_ver="not-installed"
  if [[ -x "$DST_LAUNCHER" && -x "$DST_CORE" ]]; then
    lia_ver="$("$DST_LAUNCHER" --version 2>/dev/null || echo unknown)"
  fi
  local latest_backup="none"
  if [[ -d "$BACKUPS_DIR" ]]; then
    latest_backup="$(ls -1dt "${BACKUPS_DIR}"/* 2>/dev/null | head -n 1 || echo none)"
  fi

  printf 'System aichat (/usr/bin/aichat) : %s\n' "$pacman_ver"
  printf 'LIA Local AI distribution       : %s\n' "$lia_ver"
  printf 'Core binary SHA-256             : %s (%s)\n' "$(sha256_of "$DST_CORE")" "$DST_CORE"
  printf 'Launcher SHA-256                : %s (%s)\n' "$(sha256_of "$DST_LAUNCHER")" "$DST_LAUNCHER"
  printf 'Desktop entry SHA-256           : %s (%s)\n' "$(sha256_of "$DST_DESKTOP")" "$DST_DESKTOP"
  printf 'Icon SVG SHA-256                : %s (%s)\n' "$(sha256_of "$DST_ICON")" "$DST_ICON"
  printf 'Latest backup                   : %s\n' "$latest_backup"
}

cmd_dry_run() {
  local bundle_arg="$1"
  local bdir
  bdir="$(resolve_bundle_dir "$bundle_arg")"
  verify_bundle "$bdir"
  printf '[dry-run] Bundle SHA256SUMS verified OK: %s\n' "$bdir"
  printf '[dry-run] Would back up pre-existing files to: %s/<timestamp>/\n' "$BACKUPS_DIR"
  printf '[dry-run] Would atomically install:\n'
  printf '  - %s -> %s (0755)\n' "${bdir}/bin/lia-local-ai-core" "$DST_CORE"
  printf '  - %s -> %s (0644)\n' "${bdir}/release.env" "$DST_META"
  printf '  - %s -> %s (0700)\n' "${bdir}/bin/lia-local-ai" "$DST_LAUNCHER"
  printf '  - %s -> %s (0644)\n' "${bdir}/share/applications/lia-local-ai.desktop" "$DST_DESKTOP"
  printf '  - %s -> %s (0644)\n' "${bdir}/share/icons/hicolor/scalable/apps/lia-local-ai.svg" "$DST_ICON"
  printf '[dry-run] /usr/bin/aichat and ~/.config/lia* remain untouched.\n'
}

atomic_place() {
  local src="$1"
  local dst="$2"
  local mode="$3"
  local dst_dir tmp_path
  dst_dir="$(dirname "$dst")"
  mkdir -p "$dst_dir"
  tmp_path="${dst_dir}/.$(basename "$dst").tmp.$$"
  install -m "$mode" "$src" "$tmp_path"
  mv -f "$tmp_path" "$dst"
}

backup_one() {
  local key="$1"
  local dst="$2"
  local bdir="$3"
  local manifest="$4"
  local sums="$5"
  if [[ -f "$dst" ]]; then
    cp -p "$dst" "${bdir}/${key}.orig"
    sha256sum "${bdir}/${key}.orig" >> "$sums"
    printf '%s_existed=1\n%s_sha256=%s\n' "$key" "$key" "$(sha256_of "$dst")" >> "$manifest"
  else
    printf '%s_existed=0\n%s_sha256=absent\n' "$key" "$key" >> "$manifest"
  fi
}

cmd_install() {
  local bundle_arg="$1"
  local bdir
  bdir="$(resolve_bundle_dir "$bundle_arg")"
  verify_bundle "$bdir"

  mkdir -p "$BIN_DIR" "$APPS_DIR" "$ICONS_DIR" "$LICENSES_DIR" "$BACKUPS_DIR"

  local ts backup_dir manifest sums
  ts="$(date +%Y%m%dT%H%M%S)-$$"
  backup_dir="${BACKUPS_DIR}/${ts}"
  mkdir -p "$backup_dir"
  chmod 700 "$backup_dir"
  manifest="${backup_dir}/manifest.env"
  sums="${backup_dir}/backup.sha256"

  printf 'timestamp=%s\n' "$ts" > "$manifest"
  : > "$sums"

  backup_one "core" "$DST_CORE" "$backup_dir" "$manifest" "$sums"
  backup_one "meta" "$DST_META" "$backup_dir" "$manifest" "$sums"
  backup_one "launcher" "$DST_LAUNCHER" "$backup_dir" "$manifest" "$sums"
  backup_one "desktop" "$DST_DESKTOP" "$backup_dir" "$manifest" "$sums"
  backup_one "icon" "$DST_ICON" "$backup_dir" "$manifest" "$sums"

  # Atomic placement (core + metadata first, then launcher, then desktop/icon/licenses)
  atomic_place "${bdir}/bin/lia-local-ai-core" "$DST_CORE" 0755
  atomic_place "${bdir}/release.env" "$DST_META" 0644
  atomic_place "${bdir}/bin/lia-local-ai" "$DST_LAUNCHER" 0700
  atomic_place "${bdir}/share/applications/lia-local-ai.desktop" "$DST_DESKTOP" 0644
  atomic_place "${bdir}/share/icons/hicolor/scalable/apps/lia-local-ai.svg" "$DST_ICON" 0644
  atomic_place "${bdir}/licenses/LICENSE-MIT" "${LICENSES_DIR}/LICENSE-MIT" 0644
  atomic_place "${bdir}/licenses/LICENSE-APACHE" "${LICENSES_DIR}/LICENSE-APACHE" 0644

  printf 'Installed LIA Local AI atomically (zero sudo, /usr/bin/aichat untouched).\n'
  printf 'Version : %s\n' "$("$DST_LAUNCHER" --version)"
  printf 'Backup  : %s\n' "$backup_dir"
}

restore_one() {
  local key="$1"
  local dst="$2"
  local bdir="$3"
  local existed="$4"
  local expected_sha="$5"
  if [[ "$existed" == "1" ]]; then
    local dst_dir tmp_path
    dst_dir="$(dirname "$dst")"
    mkdir -p "$dst_dir"
    tmp_path="${dst_dir}/.$(basename "$dst").rollback.$$"
    cp -p "${bdir}/${key}.orig" "$tmp_path"
    mv -f "$tmp_path" "$dst"
    [[ "$(sha256_of "$dst")" == "$expected_sha" ]] || {
      printf 'Rollback SHA-256 verification failed for %s\n' "$dst" >&2
      exit 1
    }
  else
    rm -f "$dst"
  fi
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

  if [[ -s "${backup_dir}/backup.sha256" ]]; then
    sha256sum -c "${backup_dir}/backup.sha256" >/dev/null
  fi

  declare -A M=()
  local k v
  while IFS='=' read -r k v; do
    [[ -n "$k" ]] && M["$k"]="$v"
  done < "${backup_dir}/manifest.env"

  restore_one "launcher" "$DST_LAUNCHER" "$backup_dir" "${M[launcher_existed]:-0}" "${M[launcher_sha256]:-}"
  restore_one "core" "$DST_CORE" "$backup_dir" "${M[core_existed]:-0}" "${M[core_sha256]:-}"
  restore_one "meta" "$DST_META" "$backup_dir" "${M[meta_existed]:-0}" "${M[meta_sha256]:-}"
  restore_one "desktop" "$DST_DESKTOP" "$backup_dir" "${M[desktop_existed]:-0}" "${M[desktop_sha256]:-}"
  restore_one "icon" "$DST_ICON" "$backup_dir" "${M[icon_existed]:-0}" "${M[icon_sha256]:-}"

  printf 'Rollback completed and SHA-256 verified from: %s\n' "$backup_dir"
}

CMD=""
BUNDLE_ARG=""
ROLLBACK_ARG=""

while (( $# > 0 )); do
  case "$1" in
    --status | --dry-run | --install | --update | --rollback)
      CMD="$1"
      shift
      if [[ "$CMD" == "--rollback" && $# -gt 0 && "$1" != -* ]]; then
        ROLLBACK_ARG="$1"
        shift
      fi
      ;;
    --bundle)
      [[ $# -ge 2 ]] || { printf '--bundle requires a path argument.\n' >&2; exit 2; }
      BUNDLE_ARG="$2"
      shift 2
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      printf 'Unknown argument: %s\n' "$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

case "$CMD" in
  --status) cmd_status ;;
  --dry-run)
    [[ -n "$BUNDLE_ARG" ]] || { printf '--dry-run requires --bundle <DIR|TGZ>.\n' >&2; exit 2; }
    cmd_dry_run "$BUNDLE_ARG"
    ;;
  --install | --update)
    [[ -n "$BUNDLE_ARG" ]] || { printf '%s requires --bundle <DIR|TGZ>.\n' "$CMD" >&2; exit 2; }
    cmd_install "$BUNDLE_ARG"
    ;;
  --rollback) cmd_rollback "$ROLLBACK_ARG" ;;
  *) usage >&2; exit 2 ;;
esac
