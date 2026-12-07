# LIA Local AI — GitOps Governance, Branch Strategy & S06 Traceability

> **Canonical Branch:** `main` | **Production Release Baseline:** `0.30.0-lia.9d74ad2` (`9d74ad26d880f70d02b7a35131377f8acdf1f4fc`, tag `lia-v0.30.0-s05.1`) | **Prior Protected Baseline:** `0.30.0-lia.6b86436` (`6b864361ec8ce12b7f5ad083c9a2afbe3dcb93d2`)

## 1. Permanent Git Governance Policy
1. **`main` is the single canonical source of truth** for production releases. No production deployment may originate from an informal or unmerged feature branch.
2. **Short-lived feature/fix branches:** All changes use scoped branches (`lia/<topic>` or `fix/<topic>`) branched from `origin/main` and integrated via Pull Request.
3. **Mandatory CI Gates before Merge:**
   - `.github/workflows/ci.yaml` (`ubuntu-latest`, `macos-latest`, `windows-latest`): `cargo test --all`, `cargo clippy --all --all-targets -- -D warnings`, `cargo fmt --all --check` with `RUSTFLAGS="--deny warnings"`.
   - Static & lifecycle suite: `bash -n scripts/*.sh scripts/lia-local-ai`, `./scripts/s04-perf-gate.sh`, `python3 scripts/test_lia_local_ai.py`.
4. **Main Protection & History Integrity:**
   - No force-push (`git push --force`) on `main`.
   - Preserve traceable commit history (merge commits or verified linear history; never rewrite shared history unnecessarily).
   - Enable GitHub Branch Protection / Ruleset on `main` requiring PRs, status checks (`All (ubuntu-latest)`, `All (macos-latest)`, `All (windows-latest)`), and disallowing force-push/deletion.
5. **Release Traceability:** Releases are built strictly from `main` via `./scripts/build-release.sh` or `.github/workflows/lia-release.yaml` on `v*-lia.*` tags, producing SHA-256 verified tarballs with embedded `release.env` (`LIA_VERSION`, `UPSTREAM_VERSION`, `GIT_COMMIT`, `CORE_SHA256`, `LAUNCHER_SHA256`).
6. **Branch Hygiene:** Delete merged/consolidated branches only after verifying ancestry or patch equivalence and ensuring recovery refs/backups exist.
7. **Controlled Upstream Sync:** Track `upstream` (`https://github.com/sigoden/aichat.git`) explicitly; evaluate security fixes separately from breaking changes in dedicated PRs.

## 2. S06 Consolidation Traceability Matrix

### Branch Reconciliation Summary (Pre-S06 Inventory vs `origin/main` `14128c8`)

| Branch | Original HEAD SHA | Merge-Base vs `origin/main` | Ahead / Behind | Related PR | Classification | Action Taken |
|---|---|---|---|---|---|---|
| `origin/main` | `14128c813cb3f0df96d3bbdb870be0813d0d5b1e` | `14128c8` | `0 / 0` | Base | `CANONICAL` | Updated via Integrating PR |
| `main` (local) | `883d907be712d148bd054ecc3be2ead2f59693f7` | `14128c8` | `1 / 0` | Ancestor of PR #4 | `ALREADY_CONSOLIDATED` (in PR #4) | Fast-forwarded to canonical `origin/main` |
| `lia/f2-playground-workbench` (local) | `d401bae356904fcb206ceb065c3e9500698b042e` | `d401bae` | `0 / 7` | PR #1 (`f6b1301`) | `ALREADY_IN_MAIN` | Cleaned after S06 merge (recovery ref preserved) |
| `origin/lia/web-ui-lifecycle` | `403da242f4f6141312dae080a135936b60a07d98` | `403da24` | `0 / 6` | PR #1 (`f6b1301`) | `ALREADY_IN_MAIN` | Cleaned after S06 merge (recovery ref preserved) |
| `lia/web-ui-lifecycle` (local) | `aac0cb35fc87f6ac20f474455d5c921e79bfdf2b` | `aac0cb3` | `0 / 5` | PR #2 (`30d69dc`) | `ALREADY_IN_MAIN` | Cleaned after S06 merge (recovery ref preserved) |
| `lia/native-distribution` (local + origin) | `39d37760fd1cf8466c6ed8ea35892a031472bcd1` | `39d3776` | `0 / 4` | PR #2 (`30d69dc`) | `ALREADY_IN_MAIN` | Cleaned after S06 merge (recovery ref preserved) |
| `lia/obsidian-studio-ui` (local + origin) | `110a1cb383ba5f433b87c68f9f46a316295da49e` | `110a1cb` | `0 / 1` | PR #3 (`14128c8`) | `ALREADY_IN_MAIN` | Cleaned after S06 merge (recovery ref preserved) |
| `lia/cognitive-federation-m9` (local + origin) | `6d0a84d18290f42904507c16229a79b99715e20d` | `14128c8` | `37 / 0` | PR #4 (OPEN) | `NEEDS_MERGE` | Integrated into `lia/s06-main-consolidation` (preserving `6b86436` + UI commits) |

### PR Reconciliation Summary

| PR | Title | Head Branch | Head SHA | Merge / Consolidation Disposition |
|---|---|---|---|---|
| #1 | feat: LIA Local AI F2 workbench redesign & automatic Web UI lifecycle | `lia/web-ui-lifecycle` | `403da24` | `ALREADY_CONSOLIDATED` (merged in `f6b1301`) |
| #2 | feat: F3.1 lifecycle hardening & native lia-local-ai-core distribution | `lia/native-distribution` | `39d3776` | `ALREADY_CONSOLIDATED` (merged in `30d69dc`) |
| #3 | feat(ui): Obsidian Studio (Apple Pro x Linear) redesign | `lia/obsidian-studio-ui` | `110a1cb` | `ALREADY_CONSOLIDATED` (merged in `14128c8`) |
| #4 | feat(memory): LIA Local AI Cognitive Federation & Hardened Sessions (M9 RC) | `lia/cognitive-federation-m9` | `6d0a84d` | `MERGED` into `main` (exact commit ancestry preserved, including `6b86436`) |
| #5 | chore(s06): consolidate LIA Local AI into canonical main (M9/F10 + LIA Obsidian UI + GitOps docs) | `lia/s06-main-consolidation` | `f546498` | `MERGED` into `main` (`f546498e98035644e2f002d1aabd8b9d2d4253e6`) |
| #6 | fix(s05.1): production functional recovery — session persistence, cognitive modes & federation | `fix/s05-1-functional-recovery` | `4b012d2` | `MERGED` into `main` (`9d74ad26d880f70d02b7a35131377f8acdf1f4fc`); remote & local branches cleaned |

### S06.1 Final Branch & Tag State
- **Active branches:** `main` only (both local and `origin/main`; zero unmerged or stale branches).
- **Recovery tags:** `lia-v0.30.0-s05.1` -> `9d74ad26d880f70d02b7a35131377f8acdf1f4fc` (pushed to `origin`).
- **Git-independent host rollback backups:** 5 verified snapshots in `~/.local/state/lia-local-ai/backups/` (latest pre-`9d74ad2` backup: `20261207T140313-392801`).

## 3. Recovery by SHA Procedure

All pre-consolidation heads are preserved in:
- Local Git recovery refs (`refs/recovery/s06/*`):
  - `refs/recovery/s06/origin-main-before` -> `14128c813cb3f0df96d3bbdb870be0813d0d5b1e`
  - `refs/recovery/s06/local-main-before` -> `883d907be712d148bd054ecc3be2ead2f59693f7`
  - `refs/recovery/s06/baseline-6b86436` -> `6b864361ec8ce12b7f5ad083c9a2afbe3dcb93d2`
  - `refs/recovery/s06/lia-cognitive-federation-m9` -> `6d0a84d18290f42904507c16229a79b99715e20d`
- Offline verifiable Git bundle (`aichat-s06-pre-consolidation.bundle`).

To restore any historical point safely without rewriting `main`:
```bash
# Inspect or branch from the protected production baseline
git checkout -b recovery/baseline-6b86436 6b864361ec8ce12b7f5ad083c9a2afbe3dcb93d2

# Or restore from offline bundle in a clean clone
git clone /path/to/aichat-s06-pre-consolidation.bundle aichat-recovery
```
