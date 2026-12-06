#!/usr/bin/env python3
"""Automated 13-case test suite for scripts/lia-local-ai.

Uses 100% synthetic local HTTP servers and fake browser shims.
Zero real inference, zero GPU usage, zero productive config touched.
"""

import http.server
import json
import os
import shutil
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
LAUNCHER = REPO_ROOT / "scripts" / "lia-local-ai"


def get_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_for_file(path: Path, timeout: float = 5.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if path.exists() and path.stat().st_size > 0:
            return True
        time.sleep(0.05)
    return False


def pid_alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def make_fake_aichat(bin_dir: Path, state_dir: Path) -> Path:
    """Create a synthetic aichat executable that simulates CLI & --serve modes."""
    fake = bin_dir / "fake-aichat"
    script = f"""#!/usr/bin/env python3
import http.server, json, os, signal, socketserver, sys, time
from pathlib import Path

state_dir = Path({str(state_dir)!r})
args = sys.argv[1:]

# CLI passthrough mode
if "--serve" not in args:
    log = state_dir / "cli_calls.jsonl"
    with log.open("a") as f:
        f.write(json.dumps({{"args": args}}) + "\\n")
    if "--version" in args:
        print("aichat 0.30.0 (synthetic)")
    else:
        print("CLI_PASSTHROUGH:" + " ".join(args))
    sys.exit(0)

# Serve mode
idx = args.index("--serve")
addr = args[idx + 1] if idx + 1 < len(args) else "127.0.0.1:18080"
host, port_s = addr.rsplit(":", 1)
port = int(port_s)

# Record spawn
with (state_dir / "spawns.log").open("a") as f:
    f.write(f"{{os.getpid()}}\\n")

if os.environ.get("FAKE_CRASH_IMMEDIATELY") == "1":
    print("simulated startup crash", file=sys.stderr)
    sys.exit(1)

delay_s = float(os.environ.get("FAKE_STARTUP_DELAY_SEC", "0"))
if delay_s > 0:
    time.sleep(delay_s)

requests_log = state_dir / "http_requests.jsonl"

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, fmt, *a):
        pass
    def _record(self, method):
        with requests_log.open("a") as f:
            f.write(json.dumps({{"method": method, "path": self.path}}) + "\\n")
    def do_GET(self):
        self._record("GET")
        if self.path.startswith("/playground"):
            body = b"<!doctype html><title>LIA Local AI</title><h1>LIA Local AI</h1>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif self.path.startswith("/v1/models"):
            body = json.dumps({{"data": [{{"id": "local:qwen36-35b-poly-q2"}}]}}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_response(404)
            self.end_headers()
    def do_POST(self):
        self._record("POST")
        self.send_response(200)
        self.end_headers()

class ReusableServer(socketserver.TCPServer):
    allow_reuse_address = True

httpd = ReusableServer((host, port), Handler)

def handle_sig(signum, frame):
    threading.Thread(target=httpd.shutdown, daemon=True).start()

import threading
signal.signal(signal.SIGTERM, handle_sig)
signal.signal(signal.SIGINT, handle_sig)

try:
    httpd.serve_forever(poll_interval=0.05)
finally:
    httpd.server_close()
"""
    fake.write_text(script, encoding="utf-8")
    fake.chmod(0o755)
    return fake


def make_fake_omarchy_opener(bin_dir: Path, log_file: Path) -> Path:
    opener = bin_dir / "omarchy-launch-or-focus-webapp"
    script = f"""#!/usr/bin/env bash
printf '%s\\n' "$*" >> {str(log_file)!r}
exit 0
"""
    opener.write_text(script, encoding="utf-8")
    opener.chmod(0o755)
    return opener


class TestLiaLocalAiLifecycle(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="lia-lifecycle-test-"))
        self.bin_dir = self.tmp / "bin"
        self.bin_dir.mkdir()
        self.state_dir = self.tmp / "state"
        self.state_dir.mkdir()
        self.runtime_dir = self.tmp / "runtime"
        self.browser_log = self.state_dir / "browser_opens.log"
        self.fake_aichat = make_fake_aichat(self.bin_dir, self.state_dir)
        make_fake_omarchy_opener(self.bin_dir, self.browser_log)
        self.spawned_procs = []

    def tearDown(self):
        for p in self.spawned_procs:
            if p.poll() is None:
                p.terminate()
                try:
                    p.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    p.kill()
            if p.stdout:
                p.stdout.close()
            if p.stderr:
                p.stderr.close()
        # Clean up any detached synthetic servers recorded in spawns.log
        spawns_file = self.state_dir / "spawns.log"
        if spawns_file.exists():
            for line in spawns_file.read_text().splitlines():
                line = line.strip()
                if line.isdigit():
                    pid = int(line)
                    if pid_alive(pid):
                        try:
                            os.kill(pid, signal.SIGTERM)
                        except OSError:
                            pass
            time.sleep(0.15)
        shutil.rmtree(self.tmp, ignore_errors=True)

    def base_env(self, *, headless=False, strip_browsers=False, extra=None):
        env = os.environ.copy()
        env["LIA_CORE_BIN"] = str(self.fake_aichat)
        env["LIA_RUNTIME_DIR"] = str(self.runtime_dir)
        env["LIA_SKIP_ENV_GUARDS"] = "1"
        env["LIA_STARTUP_TIMEOUT_MS"] = "6000"
        env.pop("CI", None)
        env.pop("SSH_CONNECTION", None)
        env.pop("SSH_TTY", None)
        env.pop("LIA_FORCE_HEADLESS", None)

        if headless:
            env.pop("DISPLAY", None)
            env.pop("WAYLAND_DISPLAY", None)
        else:
            env["DISPLAY"] = ":99"

        if strip_browsers:
            # Build minimal PATH with core utilities (bash, curl, python3, flock, sleep, sed, awk, rm, mkdir, chmod, id, uname) but NO browser openers
            safe_bin = self.tmp / "minimal-bin"
            safe_bin.mkdir(exist_ok=True)
            for tool in ("bash", "curl", "python3", "flock", "sleep", "sed", "awk", "rm", "mv", "mkdir", "chmod", "id", "uname", "setsid", "nohup", "kill"):
                found = shutil.which(tool)
                if found:
                    dst = safe_bin / tool
                    if not dst.exists():
                        dst.symlink_to(found)
            env["PATH"] = str(safe_bin)
        else:
            env["PATH"] = f"{self.bin_dir}:{env.get('PATH', '')}"

        if extra:
            env.update(extra)
        return env

    # 1. Primeira inicialização + 10. Encerramento gracioso + 12. Sem carregamento de modelos
    def test_01_10_12_first_startup_graceful_shutdown_and_no_model_loading(self):
        port = get_free_port()
        proc = subprocess.Popen(
            [str(LAUNCHER), "--serve", f"127.0.0.1:{port}"],
            env=self.base_env(),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        self.spawned_procs.append(proc)

        self.assertTrue(wait_for_file(self.browser_log, timeout=5.0), "Browser should open once server is ready")
        opens = self.browser_log.read_text().strip().splitlines()
        self.assertEqual(len(opens), 1)
        self.assertIn(f"http://127.0.0.1:{port}/playground", opens[0])

        # Verify structured state file exists (0600) & child server is alive
        state_file = self.runtime_dir / f"serve-127.0.0.1_{port}.state"
        self.assertTrue(state_file.exists())
        self.assertEqual(stat.S_IMODE(state_file.stat().st_mode), 0o600)
        state_kv = dict(line.split("=", 1) for line in state_file.read_text().strip().splitlines() if "=" in line)
        child_pid = int(state_kv["pid"])
        self.assertTrue(pid_alive(child_pid))
        self.assertTrue(state_kv.get("starttime"))

        # Check runtime dir permissions (0700)
        self.assertEqual(stat.S_IMODE(self.runtime_dir.stat().st_mode), 0o700)

        # Case 12: assert ZERO inference/model-loading requests
        req_lines = (self.state_dir / "http_requests.jsonl").read_text().strip().splitlines()
        reqs = [json.loads(x) for x in req_lines]
        self.assertTrue(any(r["path"] == "/playground" for r in reqs))
        self.assertTrue(any(r["path"] == "/v1/models" for r in reqs))
        self.assertFalse(any("/chat/completions" in r["path"] or "/embeddings" in r["path"] or "/rerank" in r["path"] for r in reqs))

        # Case 10: graceful SIGTERM shutdown leaves zero orphans
        proc.send_signal(signal.SIGTERM)
        proc.wait(timeout=5)
        time.sleep(0.2)
        self.assertFalse(pid_alive(child_pid), "Child server process must not remain orphaned after SIGTERM")
        self.assertFalse(state_file.exists(), "State file must be cleaned on graceful shutdown")

    # 2. Servidor já ativo (reutilização idempotente)
    def test_02_reuse_existing_server(self):
        port = get_free_port()
        # Start first server via --web
        r1 = subprocess.run(
            [str(LAUNCHER), "--web", f"127.0.0.1:{port}"],
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(r1.returncode, 0, r1.stderr)
        spawns_after_1 = (self.state_dir / "spawns.log").read_text().strip().splitlines()
        self.assertEqual(len(spawns_after_1), 1)

        # Second invocation with --serve must reuse without spawning a second server
        r2 = subprocess.run(
            [str(LAUNCHER), "--serve", f"127.0.0.1:{port}"],
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(r2.returncode, 0, r2.stderr)
        self.assertIn("reusing running server", r2.stdout)
        spawns_after_2 = (self.state_dir / "spawns.log").read_text().strip().splitlines()
        self.assertEqual(len(spawns_after_2), 1, "Must NOT spawn a duplicate server when valid instance is running")

    # 3. Porta ocupada por serviço diferente
    def test_03_port_occupied_by_foreign_service(self):
        port = get_free_port()

        class ForeignHandler(http.server.BaseHTTPRequestHandler):
            def log_message(self, fmt, *a):
                pass
            def do_GET(self):
                body = b"<html><title>Foreign Service</title></html>"
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        foreign = http.server.HTTPServer(("127.0.0.1", port), ForeignHandler)
        t = threading.Thread(target=foreign.serve_forever, daemon=True)
        t.start()
        try:
            r = subprocess.run(
                [str(LAUNCHER), "--serve", f"127.0.0.1:{port}"],
                env=self.base_env(),
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertNotEqual(r.returncode, 0, "Must fail when port is occupied by foreign service")
            self.assertIn("different service", r.stderr)
            self.assertFalse(self.browser_log.exists(), "Must NOT open browser for foreign service")
            # Foreign service must still be alive and untouched
            self.assertTrue(t.is_alive())
        finally:
            foreign.shutdown()
            foreign.server_close()

    # 4. Inicialização lenta (readiness dinâmica)
    def test_04_slow_startup(self):
        port = get_free_port()
        t0 = time.monotonic()
        r = subprocess.run(
            [str(LAUNCHER), "--web", f"127.0.0.1:{port}"],
            env=self.base_env(extra={"FAKE_STARTUP_DELAY_SEC": "1.2"}),
            capture_output=True,
            text=True,
            timeout=10,
        )
        elapsed = time.monotonic() - t0
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertGreaterEqual(elapsed, 1.1)
        self.assertTrue(wait_for_file(self.browser_log, timeout=2.0), "Browser should open once slow server is ready")
        self.assertEqual(len(self.browser_log.read_text().strip().splitlines()), 1)

    # 5. Falha de inicialização (fail-fast)
    def test_05_startup_failure_fast_exit(self):
        port = get_free_port()
        t0 = time.monotonic()
        r = subprocess.run(
            [str(LAUNCHER), "--serve", f"127.0.0.1:{port}"],
            env=self.base_env(extra={"FAKE_CRASH_IMMEDIATELY": "1", "LIA_STARTUP_TIMEOUT_MS": "10000"}),
            capture_output=True,
            text=True,
            timeout=10,
        )
        elapsed = time.monotonic() - t0
        self.assertNotEqual(r.returncode, 0)
        self.assertLess(elapsed, 3.0, "Should detect child exit immediately instead of waiting full timeout")
        self.assertFalse(self.browser_log.exists())

    # 6. Navegador indisponível
    def test_06_browser_unavailable(self):
        port = get_free_port()
        r = subprocess.run(
            [str(LAUNCHER), "--web", f"127.0.0.1:{port}"],
            env=self.base_env(strip_browsers=True),
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("no browser opener available", r.stderr)
        self.assertIn(f"http://127.0.0.1:{port}/playground", r.stdout)

    # 7. Ambiente headless
    def test_07_headless_environment(self):
        port = get_free_port()
        r = subprocess.run(
            [str(LAUNCHER), "--web", f"127.0.0.1:{port}"],
            env=self.base_env(headless=True),
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("headless", r.stdout.lower())
        self.assertFalse(self.browser_log.exists(), "Must NOT invoke browser in headless environment")

    # 8. Flag --no-browser
    def test_08_no_browser_flag(self):
        port = get_free_port()
        r = subprocess.run(
            [str(LAUNCHER), "--web", f"127.0.0.1:{port}", "--no-browser"],
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("--no-browser", r.stdout)
        self.assertFalse(self.browser_log.exists(), "Must NOT invoke browser when --no-browser is set")

    # 9. Inicializações simultâneas (flock serialization)
    def test_09_simultaneous_startups(self):
        port = get_free_port()
        env = self.base_env(extra={"FAKE_STARTUP_DELAY_SEC": "0.6"})
        p1 = subprocess.Popen([str(LAUNCHER), "--web", f"127.0.0.1:{port}"], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        p2 = subprocess.Popen([str(LAUNCHER), "--web", f"127.0.0.1:{port}"], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        out1, err1 = p1.communicate(timeout=10)
        out2, err2 = p2.communicate(timeout=10)
        self.assertEqual(p1.returncode, 0, err1)
        self.assertEqual(p2.returncode, 0, err2)
        spawns = (self.state_dir / "spawns.log").read_text().strip().splitlines()
        self.assertEqual(len(spawns), 1, f"Expected exactly 1 server spawn across concurrent starts, got {len(spawns)}")
        combined = out1 + out2
        self.assertIn("reusing running server", combined)

    # 11. Preservação do CLI original + identificação inequívoca --version
    def test_11_preserve_original_cli(self):
        r1 = subprocess.run([str(LAUNCHER), "--version"], env=self.base_env(), capture_output=True, text=True, timeout=5)
        self.assertEqual(r1.returncode, 0, r1.stderr)
        self.assertIn("lia-local-ai ", r1.stdout)
        self.assertIn("upstream aichat 0.30.0", r1.stdout)
        self.assertIn(f"core: {self.fake_aichat}", r1.stdout)

        r2 = subprocess.run([str(LAUNCHER), "-m", "local:qwen36-35b-poly-q2", "hello"], env=self.base_env(), capture_output=True, text=True, timeout=5)
        self.assertEqual(r2.returncode, 0, r2.stderr)
        self.assertIn("CLI_PASSTHROUGH:-m local:qwen36-35b-poly-q2 hello", r2.stdout)
        self.assertFalse(self.browser_log.exists())

    # 13. Ausência de regressão de segurança (injeção, URL malformada, sem tokens)
    def test_13_security_validation(self):
        pwn_marker = self.tmp / "pwned"
        r1 = subprocess.run(
            [str(LAUNCHER), "--serve", f"127.0.0.1:18080;touch {pwn_marker}"],
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=5,
        )
        self.assertNotEqual(r1.returncode, 0)
        self.assertFalse(pwn_marker.exists(), "Shell injection must never execute")
        self.assertFalse(self.browser_log.exists())

        r2 = subprocess.run(
            [str(LAUNCHER), "--serve", "127.0.0.1:18080/playground?token=secret123"],
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=5,
        )
        self.assertNotEqual(r2.returncode, 0)
        self.assertFalse(self.browser_log.exists())

    # 14. Gate 2: flock FD 9 is NOT inherited by detached --web server
    def test_14_flock_fd_not_inherited(self):
        port = get_free_port()
        r = subprocess.run(
            [str(LAUNCHER), "--web", f"127.0.0.1:{port}", "--no-browser"],
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        state_file = self.runtime_dir / f"serve-127.0.0.1_{port}.state"
        state_kv = dict(line.split("=", 1) for line in state_file.read_text().strip().splitlines() if "=" in line)
        child_pid = int(state_kv["pid"])
        lock_file = str(self.runtime_dir / f"serve-127.0.0.1_{port}.lock")
        fd_dir = Path(f"/proc/{child_pid}/fd")
        if fd_dir.exists():
            targets = [os.readlink(p) for p in fd_dir.iterdir() if p.is_symlink()]
            self.assertNotIn(lock_file, targets, "Detached server must NOT inherit flock FD 9")

    # 15. Gate 2: stale/reused PID state file never kills unrelated live process
    def test_15_stale_state_and_pid_reuse_protection(self):
        port = get_free_port()
        bystander = subprocess.Popen(["sleep", "30"])
        self.spawned_procs.append(bystander)
        self.runtime_dir.mkdir(parents=True, exist_ok=True)
        state_file = self.runtime_dir / f"serve-127.0.0.1_{port}.state"
        state_file.write_text(f"pid={bystander.pid}\nstarttime=999999999\nuid={os.getuid()}\naddr=127.0.0.1:{port}\n")
        r = subprocess.run(
            [str(LAUNCHER), "--web", f"127.0.0.1:{port}", "--no-browser"],
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(pid_alive(bystander.pid), "Unrelated process with mismatched starttime must NEVER be killed")

    # 16. Gate 2: non-loopback bind addresses rejected by default
    def test_16_non_loopback_rejected_by_default(self):
        for addr in ("0.0.0.0:18080", "192.168.18.10:18080"):
            r = subprocess.run(
                [str(LAUNCHER), "--serve", addr, "--no-browser"],
                env=self.base_env(),
                capture_output=True,
                text=True,
                timeout=5,
            )
            self.assertNotEqual(r.returncode, 0)
            self.assertIn("refusing non-loopback", r.stderr)

    # 17. Gate 1: production gateway key permission check fails fast without leaking key
    def test_17_production_key_permission_guard(self):
        key_file = self.tmp / "llama-api-key"
        secret_val = "sk-synthetic-never-print-987654321"
        key_file.write_text(secret_val)
        key_file.chmod(0o644)  # insecure
        env = self.base_env(extra={"LIA_SKIP_ENV_GUARDS": "0", "LIA_API_KEY_FILE": str(key_file)})
        r = subprocess.run([str(LAUNCHER), "-m", "local:qwen36", "hi"], env=env, capture_output=True, text=True, timeout=5)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("insecure permissions", r.stderr)
        self.assertNotIn(secret_val, r.stdout + r.stderr)

    # 18. Release Engineering: atomic bundle install, SHA256SUMS tampering rejection, --version & Git-independent rollback
    def test_18_atomic_bundle_installer_and_rollback(self):
        import hashlib, tarfile

        installer = REPO_ROOT / "scripts" / "install-lia-local-ai.sh"
        inst_bin = self.tmp / "inst_bin"
        inst_apps = self.tmp / "inst_apps"
        inst_icons = self.tmp / "inst_icons"
        inst_lic = self.tmp / "inst_licenses"
        inst_state = self.tmp / "inst_state"
        inst_bin.mkdir()
        orig_launcher = inst_bin / "lia-local-ai"
        orig_content = "#!/usr/bin/env bash\necho ORIGINAL_PROD_LAUNCHER\n"
        orig_launcher.write_text(orig_content)
        orig_launcher.chmod(0o700)

        # Build synthetic release bundle matching scripts/build-release.sh layout
        bname = "lia-local-ai-0.30.0-lia.test123-linux-x86_64"
        bdir = self.tmp / "dist" / bname
        for sub in ("bin", "share/applications", "share/icons/hicolor/scalable/apps", "licenses"):
            (bdir / sub).mkdir(parents=True)
        shutil.copy2(self.fake_aichat, bdir / "bin/lia-local-ai-core")
        shutil.copy2(LAUNCHER, bdir / "bin/lia-local-ai")
        shutil.copy2(REPO_ROOT / "scripts/lia-local-ai.desktop", bdir / "share/applications/lia-local-ai.desktop")
        shutil.copy2(REPO_ROOT / "assets/lia-local-ai.svg", bdir / "share/icons/hicolor/scalable/apps/lia-local-ai.svg")
        shutil.copy2(REPO_ROOT / "LICENSE-MIT", bdir / "licenses/LICENSE-MIT")
        shutil.copy2(REPO_ROOT / "LICENSE-APACHE", bdir / "licenses/LICENSE-APACHE")
        (bdir / "release.env").write_text(
            "LIA_VERSION=0.30.0-lia.test123\nUPSTREAM_VERSION=0.30.0\nGIT_COMMIT=test123\nTARGET_ARCH=linux-x86_64\n"
        )
        rel_files = [
            "bin/lia-local-ai-core",
            "bin/lia-local-ai",
            "share/applications/lia-local-ai.desktop",
            "share/icons/hicolor/scalable/apps/lia-local-ai.svg",
            "licenses/LICENSE-MIT",
            "licenses/LICENSE-APACHE",
            "release.env",
        ]
        sums_lines = [f"{hashlib.sha256((bdir / rf).read_bytes()).hexdigest()}  {rf}" for rf in rel_files]
        (bdir / "SHA256SUMS").write_text("\n".join(sums_lines) + "\n")

        tar_path = self.tmp / "dist" / f"{bname}.tar.gz"
        with tarfile.open(tar_path, "w:gz") as tf:
            tf.add(bdir, arcname=bname)

        env = os.environ.copy()
        env.pop("LIA_CORE_BIN", None)
        env["LIA_INSTALL_BIN_DIR"] = str(inst_bin)
        env["LIA_INSTALL_APPS_DIR"] = str(inst_apps)
        env["LIA_INSTALL_ICONS_DIR"] = str(inst_icons)
        env["LIA_INSTALL_LICENSES_DIR"] = str(inst_lic)
        env["LIA_INSTALL_STATE_DIR"] = str(inst_state)

        r_dry = subprocess.run([str(installer), "--dry-run", "--bundle", str(tar_path)], env=env, capture_output=True, text=True, timeout=5)
        self.assertEqual(r_dry.returncode, 0, r_dry.stderr)
        self.assertEqual(orig_launcher.read_text(), orig_content, "--dry-run must not modify files")

        r_inst = subprocess.run([str(installer), "--install", "--bundle", str(tar_path)], env=env, capture_output=True, text=True, timeout=5)
        self.assertEqual(r_inst.returncode, 0, r_inst.stderr)
        self.assertTrue((inst_bin / "lia-local-ai-core").exists())
        self.assertTrue((inst_apps / "lia-local-ai.desktop").exists())
        self.assertTrue((inst_icons / "lia-local-ai.svg").exists())
        self.assertTrue((inst_lic / "LICENSE-MIT").exists())
        self.assertIn("lia-local-ai 0.30.0-lia.test123 (upstream 0.30.0, commit test123", r_inst.stdout)

        # Verify tampering with bundle causes checksum rejection
        (bdir / "release.env").write_text("LIA_VERSION=tampered\n")
        r_bad = subprocess.run([str(installer), "--update", "--bundle", str(bdir)], env=env, capture_output=True, text=True, timeout=5)
        self.assertNotEqual(r_bad.returncode, 0)
        self.assertIn("checksum verification FAILED", r_bad.stderr)

        # Verify Git-independent rollback restores original launcher & removes newly added core/desktop/icon
        r_rb = subprocess.run([str(installer), "--rollback"], env=env, capture_output=True, text=True, timeout=5)
        self.assertEqual(r_rb.returncode, 0, r_rb.stderr)
        self.assertEqual(orig_launcher.read_text(), orig_content)
        self.assertFalse((inst_bin / "lia-local-ai-core").exists())
        self.assertFalse((inst_apps / "lia-local-ai.desktop").exists())
        self.assertFalse((inst_icons / "lia-local-ai.svg").exists())

    # 19. Mandatory Contract: ZERO silent fallback to system aichat when lia-local-ai-core is absent
    def test_19_no_silent_fallback_to_system_aichat(self):
        empty_home = self.tmp / "empty_home"
        empty_home.mkdir()
        env = os.environ.copy()
        env.pop("LIA_CORE_BIN", None)
        env["HOME"] = str(empty_home)
        r = subprocess.run([str(LAUNCHER), "--version"], env=env, capture_output=True, text=True, timeout=5)
        self.assertEqual(r.returncode, 127)
        self.assertIn("refusing silent fallback to system aichat", r.stderr)


if __name__ == "__main__":
    unittest.main(verbosity=2)
