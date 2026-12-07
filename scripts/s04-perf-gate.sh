#!/usr/bin/env bash
# LIA Local AI — S04 Performance Governance Gate (F10.3)
# Validates execution-path isolation, zero aggressive polling, zero model autoload,
# and Performance Budget compliance before S05 production release.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
METRICS_JSON=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --metrics)
      METRICS_JSON="$2"
      shift 2
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

echo "[S04-PERF] 1. Static zero-bloat & Fast Path checks"
if grep -q "setInterval(" "$REPO_ROOT/assets/playground.html"; then
  echo "FAIL: Aggressive setInterval polling detected in assets/playground.html" >&2
  exit 1
fi

if awk '/async loadCatalog\(\)/,/^\s*\},/' "$REPO_ROOT/assets/playground.html" | grep -qE "loadFederationStatus|loadResourceStatus"; then
  echo "FAIL: loadCatalog() must not block UI startup with federated/GPU calls" >&2
  exit 1
fi

if ! grep -q "X-Lia-Execution-Path" "$REPO_ROOT/src/serve.rs"; then
  echo "FAIL: Execution-path header classification missing in src/serve.rs" >&2
  exit 1
fi

if ! grep -q "pub struct PerformanceGovernor" "$REPO_ROOT/src/perf/mod.rs"; then
  echo "FAIL: PerformanceGovernor missing in src/perf/mod.rs" >&2
  exit 1
fi

echo "[S04-PERF] Static checks: PASS"

if [[ -n "$METRICS_JSON" ]]; then
  echo "[S04-PERF] 2. Evaluating measured Performance Budget from $METRICS_JSON"
  python3 - "$METRICS_JSON" <<'PY'
import json, sys

with open(sys.argv[1], "r", encoding="utf-8") as f:
    m = json.load(f)

tps_loss_pct = float(m["tps_loss_pct"])
ttft_overhead_ms = float(m["warm_ttft_overhead_ms"])
idle_ram_overhead_pct = float(m["idle_client_ram_overhead_pct"])
fast_path_fed_calls = int(m.get("fast_path_federated_calls", 0))
unwanted_model_loads = int(m.get("unwanted_model_loads", 0))
critical_regressions = int(m.get("critical_regressions", 0))

failures = []
if tps_loss_pct > 3.0:
    failures.append(f"tokens/s loss {tps_loss_pct:.2f}% > 3.0%")
if ttft_overhead_ms > 100.0:
    failures.append(f"warm TTFT overhead {ttft_overhead_ms:.2f}ms > 100.0ms")
if idle_ram_overhead_pct > 10.0:
    failures.append(f"idle client RAM overhead {idle_ram_overhead_pct:.2f}% > 10.0%")
if fast_path_fed_calls > 0:
    failures.append(f"mandatory federated calls on Fast Path = {fast_path_fed_calls} > 0")
if unwanted_model_loads > 0:
    failures.append(f"unwanted model loads = {unwanted_model_loads} > 0")
if critical_regressions > 0:
    failures.append(f"critical regressions = {critical_regressions} > 0")

if failures:
    print("FAIL: S04 Performance Budget violated:")
    for item in failures:
        print("  -", item)
    sys.exit(1)

print("PASS: All S04 Performance Budget gates satisfied.")
PY
fi

echo "S04_PERF_GATE=PASS"
