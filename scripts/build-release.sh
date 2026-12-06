#!/usr/bin/env bash
# LIA Local AI — Release Build & Packaging Script (Linux x86_64)
# Preserves upstream Cargo.toml package name ("aichat"), distributes compiled binary
# as "lia-local-ai-core" with embedded custom Web UI assets, licenses, and SHA256SUMS.

set -Eeuo pipefail
umask 022

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
OUT_ROOT="${LIA_DIST_DIR:-${REPO_ROOT}/dist}"

UPSTREAM_VERSION="$(awk -F'"' '/^version[[:space:]]*=/{print $2; exit}' "${REPO_ROOT}/Cargo.toml")"
GIT_COMMIT="$(git -C "$REPO_ROOT" rev-parse --short HEAD 2>/dev/null || echo unknown)"
LIA_VERSION="${LIA_VERSION:-${UPSTREAM_VERSION}-lia.${GIT_COMMIT}}"
TARGET_ARCH="${LIA_TARGET_ARCH:-linux-x86_64}"

BUNDLE_NAME="lia-local-ai-${LIA_VERSION}-${TARGET_ARCH}"
BUNDLE_DIR="${OUT_ROOT}/${BUNDLE_NAME}"
TARBALL="${OUT_ROOT}/${BUNDLE_NAME}.tar.gz"

printf 'Building LIA Local AI release bundle...\n'
printf '  Upstream version : %s\n' "$UPSTREAM_VERSION"
printf '  LIA version      : %s\n' "$LIA_VERSION"
printf '  Git commit       : %s\n' "$GIT_COMMIT"
printf '  Target           : %s\n' "$TARGET_ARCH"

cd "$REPO_ROOT"
cargo build --release --locked

CORE_SRC="${REPO_ROOT}/target/release/aichat"
[[ -x "$CORE_SRC" ]] || { printf 'Expected compiled binary not found at %s\n' "$CORE_SRC" >&2; exit 1; }

rm -rf "$BUNDLE_DIR"
mkdir -p \
  "${BUNDLE_DIR}/bin" \
  "${BUNDLE_DIR}/share/applications" \
  "${BUNDLE_DIR}/share/icons/hicolor/scalable/apps" \
  "${BUNDLE_DIR}/licenses"

install -m 0755 "$CORE_SRC" "${BUNDLE_DIR}/bin/lia-local-ai-core"
install -m 0755 "${REPO_ROOT}/scripts/lia-local-ai" "${BUNDLE_DIR}/bin/lia-local-ai"
install -m 0644 "${REPO_ROOT}/scripts/lia-local-ai.desktop" "${BUNDLE_DIR}/share/applications/lia-local-ai.desktop"
install -m 0644 "${REPO_ROOT}/assets/lia-local-ai.svg" "${BUNDLE_DIR}/share/icons/hicolor/scalable/apps/lia-local-ai.svg"
install -m 0644 "${REPO_ROOT}/LICENSE-MIT" "${BUNDLE_DIR}/licenses/LICENSE-MIT"
install -m 0644 "${REPO_ROOT}/LICENSE-APACHE" "${BUNDLE_DIR}/licenses/LICENSE-APACHE"

CORE_SHA256="$(sha256sum "${BUNDLE_DIR}/bin/lia-local-ai-core" | awk '{ print $1 }')"
LAUNCHER_SHA256="$(sha256sum "${BUNDLE_DIR}/bin/lia-local-ai" | awk '{ print $1 }')"

cat > "${BUNDLE_DIR}/release.env" <<EOF
LIA_VERSION=${LIA_VERSION}
UPSTREAM_VERSION=${UPSTREAM_VERSION}
GIT_COMMIT=${GIT_COMMIT}
TARGET_ARCH=${TARGET_ARCH}
CORE_SHA256=${CORE_SHA256}
LAUNCHER_SHA256=${LAUNCHER_SHA256}
EOF
chmod 0644 "${BUNDLE_DIR}/release.env"

(
  cd "$BUNDLE_DIR"
  sha256sum \
    bin/lia-local-ai-core \
    bin/lia-local-ai \
    share/applications/lia-local-ai.desktop \
    share/icons/hicolor/scalable/apps/lia-local-ai.svg \
    licenses/LICENSE-MIT \
    licenses/LICENSE-APACHE \
    release.env > SHA256SUMS
)

tar -C "$OUT_ROOT" -czf "$TARBALL" "$BUNDLE_NAME"
(
  cd "$OUT_ROOT"
  sha256sum "$(basename "$TARBALL")" > "$(basename "$TARBALL").sha256"
)

printf 'Release bundle ready:\n'
printf '  Directory : %s\n' "$BUNDLE_DIR"
printf '  Tarball   : %s\n' "$TARBALL"
printf '  Checksum  : %s.sha256\n' "$TARBALL"
