# LIA Obsidian — Design System Specification

> Current portfolio palette: [AFCertus identity](AFCERTUS_PORTFOLIO.md). The token architecture and interaction guidance below still apply; legacy amber examples are historical.

Canonical visual, interaction, accessibility, and performance contract for the **LIA Local AI — Orchestrator of Local Intelligence** Web UI ([playground.html](../assets/playground.html) and [arena.html](../assets/arena.html)).

## 1. Aesthetic Direction & Core Principles

- **Direction — LIA Obsidian (Orchestrator of Local Intelligence)**: Deep obsidian-slate surfaces (`#0F1419` canvas, `#1C2026` containers) paired with warm stone secondary ink and a single hardware amber accent (`#E8822A` glow / `#FFB783` dark primary & focus ring) that signals local intelligence without noise.
- **100% Offline & Local-Only Autonomy**: Zero external CDN scripts, zero external stylesheets, zero external web fonts (`fonts.googleapis.com`, `cdn.tailwindcss.com`, `unpkg.com` are forbidden). Both Playground and Arena run from self-contained HTML, CSS, and vanilla JS embedded directly into the `aichat` binary.
- **Minimalist Initial Screen & Progressive Disclosure**:
  - When a session has 0 messages, Playground presents a calm centered hero (`max-width: 672px`) with the `88×88px` `Li^` emblem (`#lia-emblem-ring`), display title (`40px` desktop / `28px` mobile, weight `500`, tracking `-0.8px`), subtitle (`Orchestrator of Local Intelligence`), sleek capsule command bar (`>` prefix + `#chat-input` + circular amber `↑` submit), 3 quiet `.cap-pill` buttons (`Tools`, `MCP connected`, `Skills · local`), an expandable `#capability-drawer` (hidden at rest, fetched on-demand only on click), and a quiet hardware footer (`LIA Local AI · <N> session(s) active · 0 bytes sent to cloud`).
  - Governance, GPU/RAM Resource Control (Studio Mode), Federation/Knowledge Lifecycle, Capabilities/MCP/Hermes, and F10.3 Performance panels live inside the collapsible Inspector drawer (`#parameter-inspector`, closed by default) as native `<details>` accordions.
- **Trust & Perceived Control**: Sensitive capability/MCP executions and destructive actions use an accessible, non-blocking **Human Approval Modal** (`#approval-modal` / `#clear-modal`) instead of `window.confirm()`. Persistent header **Mode Chips** surface active `Studio Mode`, `Local-only`, or `Federation Offline` states even when the Inspector is closed.
- **Never Color-Only State Cues**: Every status indicator pairs semantic color with a shape/glyph and text label:
  - `●` Idle / Ready
  - `◐` Streaming / Loading
  - `✓` Completed / Online
  - `▲` Guarded / Warning / Studio Mode
  - `✕` Error / Offline
  - `⊘` Local-only

---

## 2. Three-Layer Design Token Architecture

All component styles consume **Layer 3 (Component)** or **Layer 2 (Semantic)** tokens — never raw hex values.

```
Layer 1: Primitives (--p-*)   ──► Raw palette, type scale, 4px spacing, radii, motion
Layer 2: Semantic (--bg-*, --fg-*, --status-*, --border-*, --focus-ring)  ──► Theme-aware roles
Layer 3: Component (--btn-*, --input-*, --drawer-*, --card-*, --badge-*, --toast-*)
```

### Layer 1: Primitives (`:root`)

| Category | Tokens | Values |
|---|---|---|
| **Obsidian Dark Surfaces** | `--p-obsidian-lowest` .. `--p-obsidian-highest` | `#0A0F14`, `#0F1419`, `#181C21`, `#1C2026`, `#262A30`, `#31353B` |
| **Light Alabaster Surfaces** | `--p-light-lowest` .. `--p-light-highest` | `#FFFFFF`, `#F8F9FF`, `#F0F4FC`, `#EBEEF6`, `#E5E8F0`, `#DFE2EA` |
| **Ink & Warm Outlines** | `--p-ink-dark*`, `--p-ink-light*`, `--p-outline-*` | Dark: `#DFE2EA`, `#CBB9AC`, `#B5A092`, `#554337` · Light: `#181C21`, `#554337`, `#5D4A3D`, `#887365`, `#DCC1B1` |
| **Hardware Amber Accent** | `--p-amber-glow`, `--p-amber-bright`, `--p-amber-on-primary`, `--p-amber-light-primary`, `--p-amber-hc-*` | `#E8822A`, `#FFB783`, `#4F2500`, `#944B00`, `#FFC896`, `#693400` |
| **Status** | `--p-green-*`, `--p-yellow-*`, `--p-red-*` | Dark: `#4ADE80`, `#FBBF24`, `#FB7F7F` · Light: `#146C32`, `#8A4205`, `#B91C1C` |
| **Typography** | `--font-sans`, `--font-mono` | `'Inter', system-ui, -apple-system, sans-serif` + `'JetBrains Mono', ui-monospace, monospace` (100% local, zero CDN) |
| **Type Scale** | `--text-xs` .. `--text-display` | `0.75rem`, `0.8125rem`, `0.9375rem`, `1rem`, `1.125rem`, `1.375rem`, `2.5rem` (`40px` desktop / `28px` mobile) |
| **Spacing (4px)** | `--space-1` .. `--space-8` | `4px`, `8px`, `12px`, `16px`, `20px`, `24px`, `32px` |
| **Radii** | `--radius-sm`, `--radius-md`, `--radius-lg`, `--radius-pill` | `8px`, `12px`, `18px`, `9999px` |
| **Layout** | `--topbar-height`, `--rail-width`, `--inspector-width`, `--stream-max-width`, `--hero-max-width` | `52px`, `256px`, `316px`, `740px`, `672px` |
| **Motion** | `--dur-instant`, `--dur-fast`, `--dur-base`, `--ease-out` | `80ms`, `140ms`, `240ms`, `cubic-bezier(0.2, 0, 0, 1)` |

### Layer 2: Semantic Tokens & Verified WCAG 2.2 Contrast

All foreground tokens are verified **≥ 4.5:1 (WCAG 2.2 AA)** across surface levels (`--bg-canvas`, `--bg-rail`, `--bg-surface`, `--bg-elevated`). Primary buttons (`#4F2500` on `#E8822A` = **4.79:1** in Dark; `#FFFFFF` on `#944B00` = **6.43:1** in Light) and focus rings (`#FFB783` / `#944B00`) exceed AA contrast thresholds. High-contrast mode (`@media (prefers-contrast: more)`) raises text and controls to **≥ 7:1 (WCAG AAA)**.

| Token | Dark (`[data-theme="dark"]`) | Min CR (Dark) | Light (`[data-theme="light"]`) | Min CR (Light) |
|---|---|---|---|---|
| `--bg-canvas` | `#0F1419` | — | `#F8F9FF` | — |
| `--bg-lowest` | `#0A0F14` | — | `#FFFFFF` | — |
| `--bg-rail` | `#181C21` | — | `#F0F4FC` | — |
| `--bg-surface` | `#1C2026` | — | `#EBEEF6` | — |
| `--bg-elevated` | `#262A30` | — | `#E5E8F0` | — |
| `--bg-highest` | `#31353B` | — | `#DFE2EA` | — |
| `--fg-primary` | `#DFE2EA` | **11.13:1** | `#181C21` | **13.21:1** |
| `--fg-secondary` | `#CBB9AC` | **7.60:1** | `#554337` | **7.22:1** |
| `--fg-muted` | `#B5A092` | **5.77:1** (`6.55:1` on `#1C2026`) | `#5D4A3D` | **6.45:1** |
| `--accent-text` | `#FFB783` | **8.48:1** | `#944B00` | **4.96:1** |
| `--btn-primary-fg` on `--btn-primary-bg` | `#4F2500` on `#E8822A` | **4.79:1** | `#FFFFFF` on `#944B00` | **6.43:1** |
| `--status-success` | `#4ADE80` | **8.28:1** | `#146C32` | **5.03:1** |
| `--status-warning` | `#FBBF24` | **8.64:1** | `#8A4205` | **5.66:1** |
| `--status-danger` | `#FB7F7F` | **5.84:1** | `#B91C1C` | **4.99:1** |
| `--focus-ring` | `#FFB783` | **≥ 8.48:1** | `#944B00` | **≥ 4.96:1** |

High-Contrast overrides (`@media (prefers-contrast: more)`):
- **Dark HC**: `#000000` canvas, `#FFFFFF` primary (`17.04:1` min), `#F0E6DE` secondary (`13.86:1` min), `#DDD0C5` muted (`11.28:1` min), `#FFC896` accent/focus ring (`11.32:1` min), `#000000` on `#FFC896` primary buttons, `rgba(255,255,255,0.65)` default borders.
- **Light HC**: `#FFFFFF` canvas, `#000000` primary (`17.62:1` min), `#1F1814` secondary (`14.69:1` min), `#362A22` muted (`11.66:1` min), `#693400` accent (`8.42:1` min), `#000000` focus ring, `#FFFFFF` on `#693400` primary buttons, `rgba(0,0,0,0.65)` default borders.

---

## 3. Emblem, Ambient Canvas & Capability Drawer Contract

- **`Li^` Hardware Emblem (`#lia-emblem-ring`)**:
  - `88×88px` inline SVG rounded square (`rx="22"`) in hardware amber (`--accent` / `--accent-text`) with 6 matrix micro-dots and the `Li^` monogram.
  - Interactive tactile pulse: scales smoothly `1.0 -> 1.04 -> 1.0` (`240ms cubic-bezier(0.2, 0, 0, 1)`) when the user focuses the composer, types, submits, or clicks a capability pill. Disabled when `prefers-reduced-motion: reduce` is active.
- **Ambient Hardware Halo Canvas (`<canvas id="lia-ambient-field" aria-hidden="true">`)**:
  - Full-viewport fixed canvas behind the UI (`z-index: 0`, `pointer-events: none`) rendering a subtle 60fps radial amber breathing halo centered dynamically behind `#lia-emblem-ring`, adapting in real time to the active theme:
    - **Dark (LIA Obsidian)**: `rgba(232, 130, 42, 0.09..0.31)` -> `rgba(49, 53, 59, 0.08..0.14)` -> `rgba(15, 20, 25, 0)`.
    - **Light (Alumínio Anodizado)**: `rgba(232, 130, 42, 0.11..0.33)` -> `rgba(223, 226, 234, 0.28..0.40)` -> `rgba(248, 249, 255, 0)`.
  - Respects `prefers-reduced-motion: reduce` (draws a single static subtle frame, redrawn on theme switch, no `requestAnimationFrame` loop) and pauses cleanly on `document.hidden` (`visibilitychange`), resuming when visible. Never uses `setInterval(`.
- **Zero-FOUC 3-Mode Theme Switcher (`System` / `Dark` / `Light`)**:
  - Synchronous inline `<script>` in `<head>` resolves `localStorage["lia-theme-mode"]` (`system` -> `dark` -> `light`) before `<body>` paints; listens live to `prefers-color-scheme` in `System` mode and syncs across Playground & Arena tabs via `storage` events.
  - Transient `.theme-transitioning` class applies `200ms ease-out` color/surface transitions on theme switch, disabled automatically under `prefers-reduced-motion: reduce`.
  - Light mode circular `.send-btn` preserves `#E8822A` fill with `#542800` icon (`4.64:1` AA), hovering to `#944B00` / `#FFFFFF`.
- **Progressive-Disclosure Capability Pills & `#capability-drawer`**:
  - Three quiet `.cap-pill` buttons sit below the capsule command bar in the empty state (`aria-expanded="false"`, `aria-controls="capability-drawer"`):
    1. `● Tools` (displays live count or `67` fallback)
    2. `MCP connected` (queries `/v1/capabilities/mcp/tools` on demand)
    3. `Skills · local` (queries `/v1/capabilities/discover` on demand)
  - Clicking a pill toggles `#capability-drawer` open with an amber category header and `JetBrains Mono` (`tabular-nums`) capability details; clicking again closes it.
  - **Strict S04 Rule**: Capability, MCP, federation, and resource endpoints are NEVER called inside `loadCatalog()`.

---

## 4. Shared App Shell Header & Accessibility Contract

- **Unified Header (Playground & Arena)**:
  - Left: circular icon button (Sessions toggle in Playground / Playground launcher in Arena) + `8px` amber `.brand-dot` + `LIA Local AI`.
  - Center: capsule segmented `role="tablist"` (`Playground` | `Arena`, linking `/playground` and `/arena?num=2` with active pill highlighted) + quiet persistent Mode Chips (`Studio Mode`, `Local-only`, `Fed Offline`) when active.
  - Right: capsule `+ New session` button (amber `+` icon) + workspace controls (Model Picker / Observatory / Focus / Inspector in Playground; Column Switcher / Clear in Arena) + circular Theme toggle.
- **Landmarks**: Top-level `<a class="skip-link" href="#main-content">`, `<header>`, `<nav role="tablist" aria-label="Workspace mode">`, `<aside>` drawers, `<main id="main-content">` with `<h1>`, and `<footer>`.
- **Focus & Keyboard**: Universal `:focus-visible { outline: 2px solid var(--focus-ring); outline-offset: 2px; }` with `scroll-margin-top` / `scroll-margin-bottom` (WCAG 2.4.11).
- **Target Size (WCAG 2.5.8)**: Interactive controls enforce `min-width: 32px; min-height: 32px` on desktop (`36px` on coarse pointers).
- **Live Announcements (WCAG 4.1.3)**: Dedicated `#sr-status` (`role="status" aria-live="polite"`) announces stream start, completion, abort, errors, and mode switches.
- **Scroll & Typography**: `overscroll-behavior: contain` on drawers/modals/streams; `touch-action: manipulation` on interactive controls; `font-variant-numeric: tabular-nums` on telemetry, capability pills, and the hardware footer.

---

## 5. S04 Performance Governance & Non-Regression Invariants

1. **ZERO** `setInterval(` polling in `assets/playground.html` and `assets/arena.html`.
2. `loadCatalog()` MUST NOT invoke `loadFederationStatus`, `loadResourceStatus`, MCP, or capability discovery (loaded on-demand only when the user opens Inspector or clicks a capability pill).
3. **ZERO** external CDN URLs (`tailwindcss`, `fonts.googleapis.com`, `unpkg.com`, `cdn.jsdelivr.net`).
4. Preserve `<meta name="lia-session-token" content="__LIA_SESSION_TOKEN__">`, `getSessionHeaders()`, 5-accordion Inspector, Human Approval modal, Arena Clear modal, and all `/v1/*` API contracts and DOM IDs.
5. Pass `node --check` on all extracted `<script>` blocks, `bash scripts/s04-perf-gate.sh` (`S04_PERF_GATE=PASS`), and `cargo test`.
