# LIA Local AI — Design System Specification

Canonical visual, interaction, accessibility, and performance contract for the LIA Local AI Web UI ([playground.html](../assets/playground.html) and [arena.html](../assets/arena.html)).

## 1. Aesthetic Direction & Core Principles

- **Direction — Precision Titanium Instrument**: Quiet cool-graphite dark surfaces and crisp cool-slate light surfaces with a single restrained warm-brass accent (`--accent`) reserved for active focus, LIA identity, and primary status signifiers.
- **100% Offline & Local-Only Autonomy**: Zero external CDN scripts, zero external stylesheets, zero web fonts. Both Playground and Arena run from self-contained HTML, CSS, and vanilla JS embedded directly into the `aichat` binary.
- **Progressive Disclosure**: The primary chat canvas stays calm and unobstructed. Governance, GPU/RAM Resource Control (Studio Mode), Federation/Knowledge Lifecycle, Capabilities/MCP/Hermes, and F10.3 Performance panels live inside the collapsible Inspector drawer (`#parameter-inspector`, closed by default) as native `<details>` accordions.
- **Trust & Perceived Control**: Sensitive capability/MCP executions and destructive actions use an accessible, non-blocking **Human Approval Modal** (`#approval-modal` / `#clear-modal`) instead of `window.confirm()`. Persistent top-bar **Mode Chips** surface active `Studio Mode`, `Local-only`, or `Federation Offline` states even when the Inspector is closed.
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
| **Cool Neutrals** | `--p-gray-950` .. `--p-gray-50`, `--p-white`, `--p-black` | `#0B0C0E`, `#111317`, `#16181D`, `#1E2128`, `#2C313C`, `#525A6A`, `#9299A8`, `#B4B9C4`, `#E6E9EF`, `#EEF0F4`, `#F6F7F9`, `#F3F4F6`, `#FFFFFF`, `#000000` |
| **LIA Brass Accent** | `--p-amber-400`, `--p-amber-300`, `--p-amber-700`, `--p-amber-800`, `--p-amber-hc-dark`, `--p-amber-hc-light` | `#E5AF58`, `#ECC072`, `#9A6214`, `#85520E`, `#FFD166`, `#6E4200` |
| **Status** | `--p-green-*`, `--p-yellow-*`, `--p-red-*` | Dark: `#4ADE80`, `#FBBF24`, `#F87171` · Light: `#146C32`, `#9A4A06`, `#B91C1C` |
| **Typography** | `--font-sans`, `--font-mono` | System UI stack + system monospace stack (zero external fonts) |
| **Type Scale** | `--text-xs` .. `--text-display` | `0.75rem`, `0.8125rem`, `0.9375rem` (prose, `lh: 1.62`, `max-width: 72ch`), `1rem`, `1.125rem`, `1.375rem`, `1.875rem` |
| **Spacing (4px)** | `--space-1` .. `--space-8` | `4px`, `8px`, `12px`, `16px`, `20px`, `24px`, `32px` |
| **Radii** | `--radius-sm`, `--radius-md`, `--radius-lg`, `--radius-pill` | `6px`, `10px`, `16px`, `9999px` |
| **Layout** | `--topbar-height`, `--rail-width`, `--inspector-width`, `--stream-max-width` | `48px`, `248px`, `312px`, `740px` |
| **Motion** | `--dur-instant`, `--dur-fast`, `--dur-base`, `--ease-out` | `80ms`, `140ms`, `200ms`, `cubic-bezier(0.2, 0, 0, 1)` |

### Layer 2: Semantic Tokens & Verified WCAG 2.2 Contrast

All foreground tokens are verified **≥ 4.5:1 (WCAG 2.2 AA)** against **all four** surface levels (`--bg-canvas`, `--bg-rail`, `--bg-surface`, `--bg-elevated`). High-contrast mode (`@media (prefers-contrast: more)`) raises text and borders to **≥ 7:1 (WCAG AAA)**.

| Token | Dark (`[data-theme="dark"]`) | Min CR (Dark) | Light (`[data-theme="light"]`) | Min CR (Light) |
|---|---|---|---|---|
| `--bg-canvas` | `#0B0C0E` | — | `#F6F7F9` | — |
| `--bg-rail` | `#111317` | — | `#EEF0F4` | — |
| `--bg-surface` | `#16181D` | — | `#FFFFFF` | — |
| `--bg-elevated` | `#1E2128` | — | `#E6E9EF` | — |
| `--fg-primary` | `#F3F4F6` | **14.64:1** | `#111318` | **15.28:1** |
| `--fg-secondary` | `#B4B9C4` | **8.19:1** | `#3F4654` | **7.79:1** |
| `--fg-muted` | `#9299A8` | **5.63:1** | `#525A6A` | **5.70:1** |
| `--accent-text` | `#ECC072` | **9.47:1** | `#85520E` | **5.38:1** |
| `--status-success` | `#4ADE80` | **9.25:1** | `#146C32` | **5.36:1** |
| `--status-warning` | `#FBBF24` | **9.65:1** | `#9A4A06` | **5.14:1** |
| `--status-danger` | `#F87171` | **5.82:1** | `#B91C1C` | **5.32:1** |
| `--focus-ring` | `#ECC072` | **≥ 9.4:1** | `#85520E` | **≥ 5.3:1** |

High-Contrast overrides (`@media (prefers-contrast: more)`):
- **Dark HC**: `#000000` canvas, `#FFFFFF` primary text, `#D1D5DB` muted text, `#FFD166` accent/focus ring, `rgba(255,255,255,0.6)` default borders.
- **Light HC**: `#FFFFFF` canvas, `#000000` primary text, `#374151` muted text, `#6E4200` accent text, `#000000` focus ring, `rgba(0,0,0,0.65)` default borders.

### Layer 3: Component Tokens

- **Buttons**: `--btn-primary-bg`, `--btn-primary-fg`, `--btn-secondary-bg`, `--btn-secondary-fg`, `--btn-secondary-border`, `--btn-danger-bg`, `--btn-danger-fg`, `--btn-danger-border`.
- **Inputs**: `--input-bg`, `--input-border`, `--input-border-focus`.
- **Surfaces**: `--drawer-bg`, `--card-bg`, `--badge-bg`, `--toast-bg`, `--toast-fg`.

---

## 3. Motion, Accessibility & Layout Contract

- **Landmarks**: Top-level `<a class="skip-link" href="#main-content">`, top-level `<header>`, `<nav aria-label="Workspace mode">`, `<aside>` drawers, and `<main id="main-content">`.
- **Focus & Keyboard**: Universal `:focus-visible { outline: 2px solid var(--focus-ring); outline-offset: 2px; }` with `scroll-margin-top` / `scroll-margin-bottom` so sticky headers never obscure focused controls (WCAG 2.4.11).
- **Target Size (WCAG 2.5.8)**: Interactive buttons enforce `min-width: 32px; min-height: 32px` on desktop (`36px` on coarse pointers), never below the `24×24px` floor.
- **Live Announcements (WCAG 4.1.3)**: Dedicated `#sr-status` (`role="status" aria-live="polite"`) announces stream start, completion, user abort, errors, and mode switches.
- **Reduced Motion**: `@media (prefers-reduced-motion: reduce)` collapses all durations to `0.01ms` and disables keyframe animations.
- **Scroll & Touch**: `overscroll-behavior: contain` on drawers/modals/streams; `touch-action: manipulation` on interactive controls; `font-variant-numeric: tabular-nums` on telemetry and counters.
- **Compositor-Only Transitions**: Animate `opacity`, `transform`, `background-color`, `border-color`, `color` — never `transition: all`.

---

## 4. Shared Architecture Across Playground & Arena

| Surface | Shared Contract | Specifics |
|---|---|---|
| **Playground** (`assets/playground.html`) | 3-layer tokens, Light/Dark/HC themes, 48px topbar, skip link, `#sr-status`, unified toast, zero-CDN Markdown/code/Reasoning renderer | Sessions rail, searchable Model Picker, Performance Observatory, 5-accordion Inspector (`#parameter-inspector`), Human Approval Modal (`#approval-modal`), `__LIA_SESSION_TOKEN__` + `getSessionHeaders()` |
| **Arena** (`assets/arena.html`) | Identical 3-layer tokens, Light/Dark/HC themes, 48px topbar, skip link, `#sr-status`, unified toast, zero-CDN Markdown/code/Reasoning renderer | 2–4 column side-by-side grid, `#concurrent-admission-toggle` guard, non-blocking Clear Arena confirmation modal (`#clear-modal`), URL query sync |

---

## 5. S04 Performance Governance & Non-Regression Invariants

1. **ZERO** `setInterval(` polling in `assets/playground.html` and `assets/arena.html`.
2. `loadCatalog()` MUST NOT invoke `loadFederationStatus` or `loadResourceStatus` (loaded on-demand only when the Inspector opens or the user clicks refresh).
3. **ZERO** external CDN URLs (`unpkg.com`, `cdn.jsdelivr.net`, `fonts.googleapis.com`, etc.).
4. Preserve `<meta name="lia-session-token" content="__LIA_SESSION_TOKEN__">`, `getSessionHeaders()`, and all `/v1/*` API contracts and DOM IDs.
5. Pass `bash scripts/s04-perf-gate.sh`, `node --check` on extracted `<script>` blocks, and `cargo test`.
