# LIA Local AI · by AFCertus — Design System Specification

Canonical visual, interaction, accessibility, and performance contract for the **LIA Local AI — Orchestrator of Local Intelligence · by AFCertus** Web UI ([playground.html](../assets/playground.html) and [arena.html](../assets/arena.html)).

## 1. Aesthetic Direction & Brand Hierarchy (Product vs. Holding)

- **Product:** **LIA Local AI** — *Orchestrator of Local Intelligence*.
- **Holding / Signature:** **by AFCertus** — authoritative technical graphite & electric blue identity.
- **Official AFCertus Palette (Replacing Legacy Amber):**
  - **Dark Mode (Principal — Carvão Profundo & Grafite Técnico):** Deep carbon canvas (`#0B0D12`), technical graphite elevated surfaces (`#07090D`, `#13171F`, `#1E2229`, `#262B34`, `#313742`), subtle technical borders (`#343B48` at 60–72% opacity), off-white technological ink (`#E8EAEE`), soft platinum metadata (`#A7ADB8`), AFCertus Blue primary accent (`#2563EB` with `#FFFFFF` icon/text), accessible electric blue text/prefix highlight (`#60A5FA`), and deep navy support (`#0F2D6B`).
  - **Light Mode (Alumínio / Platina Clara):** Crisp platinum canvas (`#F4F6FA`), layered aluminum surfaces (`#ECEFF5`, `#E4E8F0`, `#DCE1EB`), deep carbon text (`#0B0D12`), graphite secondary text (`#475060`), subtle borders (`#C5CCD9`), deep navy `#0F2D6B` for blue highlight text (`>= 11:1` AAA), and `#2563EB` primary send button with `#FFFFFF` icon.
- **100% Offline & Local-Only Autonomy:** Zero external CDN scripts, zero external stylesheets, zero external web fonts (`fonts.googleapis.com`, `cdn.tailwindcss.com`, `unpkg.com` are forbidden). Both Playground and Arena run from self-contained HTML, CSS, and vanilla JS embedded directly into the `lia-local-ai-core` binary.
- **Minimalist Initial Screen & Progressive Disclosure:**
  - When a session has 0 messages, Playground presents a calm centered hero (`max-width: 672px`) with the `88×88px` `Li^` brushed platinum & electric blue emblem (`#lia-emblem-ring`), display title `LIA Local AI` (`40px` desktop / `28px` mobile, Inter weight `500`, tracking `-0.8px`), subtitle `Orchestrator of Local Intelligence · by AFCertus`, sleek capsule command bar (`>` prefix in `#60A5FA`/`#0F2D6B` + `#chat-input` + circular `#2563EB` `↑` submit with `#FFFFFF` icon), 3 quiet `.cap-pill` buttons (`Tools · 67`, `MCP connected`, `77 skills · arch-lia-1.0`), an expandable `#capability-drawer` (hidden at rest, fetched on-demand only on click), and a quiet hardware footer (`LIA Local AI · by AFCertus · <N> session(s) active · 0 bytes sent to cloud` in `tabular-nums`).
  - Governance, GPU/RAM Resource Control (Studio Mode), Federation/Knowledge Lifecycle, Capabilities/MCP/Hermes, and F10.3 Performance panels live inside the collapsible Inspector drawer (`#parameter-inspector`, closed by default) as native `<details>` accordions.
- **Never Color-Only State Cues:** Every status indicator pairs semantic color with a shape/glyph and text label (`●` Idle, `◐` Streaming/Loading, `✓` Completed/Online, `▲` Warning/Studio Mode, `✕` Error/Offline, `⊘` Local-only).

---

## 2. Three-Layer Design Token Architecture

All component styles consume **Layer 3 (Component)** or **Layer 2 (Semantic)** tokens — never raw hex values.

```
Layer 1: Primitives (--p-*)   ──► Raw AFCertus palette, type scale, 4px spacing, radii, motion
Layer 2: Semantic (--bg-*, --fg-*, --accent*, --status-*, --border-*, --focus-ring)
Layer 3: Component (--btn-*, --send-btn-*, --input-*, --drawer-*, --card-*, --badge-*, --toast-*)
```

### Layer 1: Primitives (`:root`)

| Category | Tokens | Values |
|---|---|---|
| **Dark Surfaces (Carvão / Grafite)** | `--p-dark-lowest` .. `--p-dark-highest` | `#07090D`, `#0B0D12`, `#13171F`, `#1E2229`, `#262B34`, `#313742` |
| **Light Surfaces (Alumínio / Platina)** | `--p-light-lowest` .. `--p-light-highest` | `#FFFFFF`, `#F4F6FA`, `#ECEFF5`, `#E4E8F0`, `#DCE1EB`, `#D2D8E4` |
| **Ink & Technical Borders** | `--p-ink-dark*`, `--p-ink-light*`, `--p-outline-*` | Dark: `#E8EAEE`, `#A7ADB8`, `#343B48` · Light: `#0B0D12`, `#475060`, `#687385`, `#C5CCD9` |
| **Official AFCertus Blue Accent** | `--p-afc-blue`, `--p-afc-blue-bright`, `--p-afc-blue-deep`, `--p-afc-on-bright`, `--p-afc-hc-*` | `#2563EB`, `#60A5FA`, `#0F2D6B`, `#081838`, `#93C5FD`, `#0A2256` |
| **Status** | `--p-green-*`, `--p-yellow-*`, `--p-red-*` | Dark: `#4ADE80`, `#FBBF24`, `#FB7F7F` · Light: `#146C32`, `#8A4205`, `#B91C1C` |
| **Typography** | `--font-sans`, `--font-mono` | `'Inter', system-ui, -apple-system, sans-serif` + `'JetBrains Mono', ui-monospace, monospace` (100% local, zero CDN) |
| **Type Scale** | `--text-xs` .. `--text-display` | `0.75rem`, `0.8125rem`, `0.9375rem`, `1rem`, `1.125rem`, `1.375rem`, `2.5rem` (`40px` desktop / `28px` mobile) |
| **Spacing (4px)** | `--space-1` .. `--space-8` | `4px`, `8px`, `12px`, `16px`, `20px`, `24px`, `32px` |
| **Radii** | `--radius-sm`, `--radius-md`, `--radius-lg`, `--radius-pill` | `8px`, `12px`, `18px`, `9999px` |
| **Layout** | `--topbar-height`, `--rail-width`, `--inspector-width`, `--stream-max-width`, `--hero-max-width` | `52px`, `256px`, `316px`, `740px`, `672px` |
| **Motion** | `--dur-instant`, `--dur-fast`, `--dur-base`, `--ease-out` | `80ms`, `140ms`, `240ms`, `cubic-bezier(0.2, 0, 0, 1)` |

### Layer 2: Semantic Tokens & Verified WCAG 2.2 Contrast

All foreground tokens are verified **≥ 4.5:1 (WCAG 2.2 AA)** and primary/highlight text exceeds **7:1 (WCAG AAA)** across surface levels. High-contrast mode (`@media (prefers-contrast: more)`) raises all text and controls to **≥ 7:1 (WCAG AAA)**.

| Token | Dark (`[data-theme="dark"]`) | Min CR (Dark) | Light (`[data-theme="light"]`) | Min CR (Light) |
|---|---|---|---|---|
| `--bg-canvas` | `#0B0D12` | — | `#F4F6FA` | — |
| `--bg-lowest` | `#07090D` | — | `#FFFFFF` | — |
| `--bg-rail` | `#13171F` | — | `#ECEFF5` | — |
| `--bg-surface` | `#1E2229` | — | `#E4E8F0` | — |
| `--bg-elevated` | `#262B34` | — | `#DCE1EB` | — |
| `--bg-highest` | `#313742` | — | `#D2D8E4` | — |
| `--fg-primary` | `#E8EAEE` | **13.0:1** (`16.4:1` canvas) | `#0B0D12` | **15.8:1** (`17.9:1` canvas) |
| `--fg-secondary` / `--fg-muted` | `#A7ADB8` | **7.0:1** (`8.8:1` canvas) | `#475060` | **6.6:1** (`7.4:1` canvas) |
| `--accent-text` | `#60A5FA` | **5.9:1** (`7.4:1` canvas) | `#0F2D6B` | **11.1:1** (`12.5:1` canvas) |
| `--send-btn-fg` on `--send-btn-bg` | `#FFFFFF` on `#2563EB` | **5.17:1** (AA) | `#FFFFFF` on `#2563EB` | **5.17:1** (AA) |
| `--send-btn-hover-fg` on `--send-btn-hover-bg` | `#081838` on `#60A5FA` | **6.89:1** (AA+) | `#FFFFFF` on `#0F2D6B` | **13.06:1** (AAA) |
| `--status-success` | `#4ADE80` | **8.28:1** | `#146C32` | **5.03:1** |
| `--status-warning` | `#FBBF24` | **8.64:1** | `#8A4205` | **5.66:1** |
| `--status-danger` | `#FB7F7F` | **5.84:1** | `#B91C1C` | **4.99:1** |
| `--focus-ring` | `#2563EB` | AA non-text | `#2563EB` | AA non-text |

High-Contrast overrides (`@media (prefers-contrast: more)`):
- **Dark HC:** `#000000` canvas, `#FFFFFF` primary (`21:1`), `#E8EAEE` secondary, `#CBD2DF` muted, `#93C5FD` accent/focus ring (`12.1:1` AAA), `#000000` on `#93C5FD` primary/send buttons.
- **Light HC:** `#FFFFFF` canvas, `#000000` primary (`21:1`), `#151B26` secondary, `#242D3D` muted, `#0A2256` accent (`15.5:1` AAA), `#000000` focus ring, `#FFFFFF` on `#0A2256` primary/send buttons.

---

## 3. Emblem, Ambient Canvas & Capability Drawer Contract

- **`Li^` Brushed Platinum & Electric Blue Emblem (`#lia-emblem-ring`):**
  - `88×88px` inline SVG rounded square (`viewBox="0 0 96 96"`, `rx="22"`) with `#1E2229 -> #0B0D12` shell gradient, `#2563EB` border (`45%` opacity), 6 matrix micro-dots in `#A7ADB8` (`35%`), `"Li"` in brushed platinum gradient (`#E8EAEE -> #A7ADB8 -> #E8EAEE`), `"i"` dot in `#2563EB`, and `"^"` accent in electric blue gradient (`#60A5FA -> #2563EB -> #0F2D6B`).
  - Interactive tactile pulse: scales smoothly `1.0 -> 1.04 -> 1.0` (`240ms cubic-bezier(0.2, 0, 0, 1)`) on composer focus, typing, submit, or capability pill click. Disabled under `prefers-reduced-motion: reduce`.
- **Ambient Hardware Halo Canvas (`<canvas id="lia-ambient-field" aria-hidden="true">`):**
  - Full-viewport fixed canvas behind the UI (`z-index: 0`, `pointer-events: none`) rendering a 60fps radial breathing halo centered behind `#lia-emblem-ring`, adapting live to the active theme:
    - **Dark (AFCertus Dark):** `rgba(37, 99, 235, 0.14..0.38)` → `rgba(15, 45, 107, 0.14..0.26)` → `rgba(11, 13, 18, 0)`.
    - **Light (Alumínio Platina):** `rgba(37, 99, 235, 0.10..0.28)` → `rgba(220, 225, 235, 0.30..0.42)` → `rgba(244, 246, 250, 0)`.
  - Respects `prefers-reduced-motion: reduce` (single static frame, redrawn on theme switch, no `requestAnimationFrame` loop) and pauses cleanly on `document.hidden` (`visibilitychange`). Never uses `setInterval(`.
- **Zero-FOUC 3-Mode Theme Switcher (`System` / `Dark` / `Light`):**
  - Synchronous inline `<script>` in `<head>` resolves `localStorage["lia-theme-mode"]` (`system` → `dark` → `light`) before `<body>` paints; syncs live with `prefers-color-scheme` and across Playground & Arena tabs via `storage` events.
- **Progressive-Disclosure Capability Pills & `#capability-drawer`:**
  - Three quiet `.cap-pill` buttons sit below the capsule command bar in the empty state (`aria-expanded="false"`, `aria-controls="capability-drawer"`): `● Tools · 67`, `MCP connected`, and `77 skills · arch-lia-1.0`.
  - **Strict F10.3 Rule:** Capability, MCP, federation, and resource endpoints are NEVER called inside `loadCatalog()`.

---

## 4. Shared App Shell Header & Accessibility Contract

- **Unified Header (Playground & Arena):**
  - Left: circular icon button + `8px` AFCertus Blue `.brand-dot` (`#2563EB`) + `LIA Local AI`.
  - Center: capsule segmented `role="tablist"` (`Playground` | `Arena`) + persistent Mode Chips (`Studio Mode`, `Local-only`, `Fed Offline`) when active.
  - Right: capsule `+ New session` button + workspace controls + circular Theme toggle.
- **Accessibility:** Top-level skip link, semantic landmarks (`header`, `nav`, `aside`, `main` with `<h1>`, `footer`), universal `:focus-visible`, `>= 32px` targets (`36px` coarse), `#sr-status` live announcements, `overscroll-behavior: contain`, `tabular-nums` on telemetry/pills/footer.

---

## 5. F10.3 Performance Governance & Non-Regression Invariants

1. **ZERO** `setInterval(` polling in `assets/playground.html` and `assets/arena.html`.
2. `loadCatalog()` MUST NOT invoke `loadFederationStatus`, `loadResourceStatus`, MCP, or capability discovery.
3. **ZERO** external CDN URLs (`tailwindcss`, `fonts.googleapis.com`, `unpkg.com`, `cdn.jsdelivr.net`).
4. Preserve `<meta name="lia-session-token" content="__LIA_SESSION_TOKEN__">`, `getSessionHeaders()`, 5-accordion Inspector, Human Approval modal, Arena Clear modal, and all `/v1/*` API contracts and DOM IDs.
5. Pass `node --check` on all extracted `<script>` blocks, `bash scripts/s04-perf-gate.sh` (`S04_PERF_GATE=PASS`), and `cargo test --locked`.
