# LIA Local AI — Native Design System & Engineering Spec (`DESIGN.md`)

> Evolved from `sigoden/aichat` v0.30.0 (`assets/playground.html`, `assets/arena.html`) on branch `lia/f2-playground-workbench`.
> Upstream `main` (`82976d3`) remains untouched as mirror.

## 1. F0 Source Baseline & Upstream Protection
- **Product:** LIA Local AI (local-first, offline-first, native-first workbench over AIChat HTTP server).
- **Upstream Mirror:** `main` @ `82976d3` (`aichat 0.30.0`, `MIT OR Apache-2.0`).
- **Real HTTP Routes (`src/serve.rs`):** `/v1/chat/completions`, `/v1/embeddings`, `/v1/rerank`, `/v1/models`, `/v1/roles`, `/v1/rags`, `/v1/rags/search`, `/playground`, `/arena`. Sessions are client-side `localStorage`.
- **Upstream Runtime External Dependencies (`HEAD`):**
  1. `github-markdown-css@5.8.1` — **Eliminated in F2** (replaced by token-driven native CSS).
  2. `katex@0.16.11` CSS + JS, `marked@15.0.3`, `@sigodenjs/marked-katex-extension@1.0.0`, `@highlightjs/cdn-assets@11.10.0` (JS + light/dark CSS), `alpinejs@3.14.6` — **Queued for F3 (Offline & Native)** vendoring/embedding with preserved licenses (no remote Google Fonts added in F2).
- **Rollback Strategy:** `git checkout main` restores exact upstream `82976d3`; productive `~/.local/bin/lia-local-ai` and gateway are untouched.

## 2. F1 Impeccable Critique of Upstream (`HEAD`)
Auditing `HEAD:assets/playground.html` and `HEAD:assets/arena.html` across the 18 product/engineering disciplines identified concrete defects:
1. **Accessibility (WCAG 2.2 AA failures):** Clickable `<div>`s used instead of `<button>` across all toolbar/composer/message actions; duplicate `id="role"` (RAG + Role) in Playground and duplicate `id="model"` in Arena `x-for`; no `:focus-visible` ring; no `Escape` dismissal for modals/drawers; no `prefers-reduced-motion`.
2. **Functional Bugs:** `@mouseleave="messageHoveredIndex = null"` (Playground) and `@mouseleave="chat.messageHoveredIndex = null"` (Arena) mistyped `hoveredMessageIndex`, leaving message toolboxes stuck open.
3. **Security (XSS risk):** Assistant Markdown rendered via `marked.parse(...)` directly into `x-html` with zero HTML sanitization — raw `<script>`, `<img onerror=...>`, `<iframe>`, or `javascript:` links from model output could execute in the browser origin.
4. **AI Workbench & Model Discovery:** Flat `<select>` breaks down with 13+ local models; no search/filter, no distinction between configured vs active model, no Focus Mode, no truthful client-side telemetry (TTFT / tok/s), and Arena fires concurrent multi-model inference with no resource-admission guard (critical on shared LIA Studio GPU hardware).
5. **Visual Craft & Hierarchy:** Generic `Arial`, `#1652f1` raw blue, unstyled native controls, empty blank void on startup, inconsistent light/dark handling tied to `github-markdown-css` media queries.

## 3. LIA Native Design System Tokens

### Typography (Zero Remote Fonts — Local / System Only)
- `--font-sans`: `system-ui, -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", "Inter", "Noto Sans", sans-serif`
- `--font-mono`: `ui-monospace, "SF Mono", "JetBrains Mono", "Cascadia Mono", Menlo, Consolas, monospace`
- Strict usage: `--font-mono` only for code, model IDs, `<kbd>` shortcuts, and `tabular-nums` telemetry/parameters. Fixed `rem` scale (`15px` body prose, `68ch–72ch` measure, `12px` labels/hints).

### Color Tokens
- **Light (`[data-theme="light"]`, default for light OS):**
  - `--bg-canvas`: `#f4f3ef` · `--bg-surface`: `#ffffff` · `--bg-elevated`: `#faf9f6` · `--bg-code`: `#f1f0ea`
  - `--bg-hover`: `#eae8e0` · `--bg-active`: `#dfdcd2`
  - `--border-subtle`: `#e5e3da` · `--border-default`: `#d2cfc4` · `--border-strong`: `#b3afa2`
  - `--fg-primary`: `#17171a` (>15:1) · `--fg-secondary`: `#4e4f57` (>7.5:1) · `--fg-muted`: `#666770` (≥5.0:1)
  - `--accent`: `#1d4ed8` · `--accent-hover`: `#1e40af` · `--accent-soft`: `rgba(29, 78, 216, 0.09)` · `--accent-fg`: `#ffffff`
  - `--success`: `#15803d` · `--warning`: `#b45309` · `--danger`: `#dc2626` · `--danger-soft`: `rgba(220, 38, 38, 0.10)`
- **Dark (`[data-theme="dark"]`, default for dark OS):**
  - `--bg-canvas`: `#0d0e11` · `--bg-surface`: `#13151a` · `--bg-elevated`: `#1a1d24` · `--bg-code`: `#171a21`
  - `--bg-hover`: `#232732` · `--bg-active`: `#2b303d`
  - `--border-subtle`: `#232730` · `--border-default`: `#303542` · `--border-strong`: `#454c5e`
  - `--fg-primary`: `#f2f3f5` (>14:1) · `--fg-secondary`: `#a4aab8` (>6.8:1) · `--fg-muted`: `#808798` (≥4.8:1)
  - `--accent`: `#5b8dff` · `--accent-hover`: `#759fff` · `--accent-soft`: `rgba(91, 141, 255, 0.14)` · `--accent-fg`: `#ffffff`
  - `--success`: `#4ade80` · `--warning`: `#fbbf24` · `--danger`: `#f87171` · `--danger-soft`: `rgba(248, 113, 113, 0.14)`

### Geometry, Depth & Motion (Performance Engineer Veto Applied)
- **Radii:** `--radius-sm: 6px`, `--radius-md: 10px`, `--radius-lg: 14px`, `--radius-pill: 9999px`.
- **Depth:** Pure tonal layering + `1px` hairlines + restrained elevation (`--shadow-sm`, `--shadow-md`). Zero heavy `backdrop-filter`, zero glassmorphism, zero decorative gradients, zero continuous idle animations.
- **Motion:** `--dur-fast: 120ms`, `--dur-base: 180ms`, `--ease-out: cubic-bezier(0.2, 0, 0, 1)`. Full `@media (prefers-reduced-motion: reduce)` override setting transitions/animations to `0.01ms`. Idle UI is 100% static.

## 4. F2 Surface Architecture & Hardening Decisions
1. **Playground (`assets/playground.html`):**
   - **Brand:** LIA Local AI (clean geometric mark, zero SaaS clutter).
   - **Searchable Model Explorer:** Filterable dropdown/popover over `/v1/models` with search input, friendly display label + canonical ID, verified capability chips (`Vision`, `Max tokens`), and explicit `Configured` state (never loads weights on open).
   - **Focus Mode (`Ctrl/Cmd+Shift+F`):** Collapses sidebar & secondary chrome to maximize reading focus while keeping composer, model indicator, and keyboard navigation active.
   - **Truthful Performance Observatory (`Ctrl/Cmd+Shift+P` or toggle):** Collapsible, zero-polling panel reporting **only real measured values** (Selected model, Stream state, client-measured TTFT in ms, client-measured chunk/token throughput or exact `usage` if returned by gateway) and explicitly labeling unavailable hardware telemetry (`RAM / VRAM / GPU / Temp / Runtime: Unavailable — not exposed by gateway`).
   - **XSS-Safe Markdown Sanitizer:** Strict DOM-based sanitizer (`sanitizeHtml`) applied to all `marked.parse` output before `x-html`, stripping `<script>`, `<iframe>`, `<object>`, `<embed>`, `<style>`, `<form>`, all `on*` event attributes, and `javascript:`/`data:` URLs (preserving safe Markdown, highlight.js spans, KaTeX markup, and `data:image/*` only if explicitly safe).
2. **Arena (`assets/arena.html`):**
   - Same LIA Native tokens, zero Google Fonts, XSS-safe Markdown sanitizer, `prefers-reduced-motion`, and unified topbar.
   - **Resource Admission Guard (Anti-Drift / Shared GPU Safety):** Concurrent multi-model inference is gated behind an explicit user admission toggle ("Allow concurrent inference (N models)") that defaults to **OFF** on load, preventing accidental simultaneous GPU saturation while LIA Studio or other workloads share hardware.
