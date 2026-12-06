# LIA Local AI — Obsidian Studio Design System (`DESIGN.md`)

> **Aesthetic Direction:** Obsidian Studio (Apple Pro × Linear × Omarchy) — calm, sculptural, monochrome titanium & deep carbon-obsidian with surgical warm-amber state accents. Zero generic SaaS blue, zero form-dump sidebars, true Progressive Disclosure.

## 1. Spatial Architecture (Progressive Disclosure)
- **Canvas First:** On launch, the conversation canvas owns the viewport (`100dvh`). No permanent wall of parameter inputs.
- **Left Sessions Rail (`244px`, collapsible, closed by default on `< 1100px`):** Dedicated to conversation history (`Sessions`), `+ New Chat`, and a subtle footer link to `Arena` (`Playground | Arena`).
- **Whisper-Quiet Top Bar (`48px`):**
  - Left: Sessions rail toggle button.
  - Center: Sculptural **Model Pill** (warm-amber ready dot + monospace model name + subtle chevron) opening the searchable 13-model command-palette popover (`No weights loaded on browse`).
  - Right: ONLY 4 monochrome icon buttons — **Telemetry** (`Ctrl+Shift+P`), **Focus** (`Ctrl+Shift+F`), **Inspector** (`Ctrl+Shift+I`), **Theme** (Light/Dark).
- **Right Parameter Inspector (`288px`, CLOSED BY DEFAULT):** Holds `RAG`, `Role`, `System Prompt`, `Max Output Tokens`, `Temperature`, `Top P` in refined hairline rows. Opens smoothly on demand (`Ctrl+Shift+I` or Inspector icon).
- **Sculptural Empty State:** Vertically centered geometric monochrome LIA mark (with single warm-amber spark dot), quiet `LIA` wordmark + single-line subtitle (`Local intelligence, zero cloud.`), and 3 whisper-quiet inline prompt starters below the sculptural composer (no boxed quiz cards, no `<kbd>` README clutter).

## 2. Color & Materiality Tokens (Zero Generic Blue)

### Dark Theme — Obsidian Studio (`[data-theme="dark"]`, primary)
- `--bg-canvas`: `#09090b` (pure matte obsidian)
- `--bg-rail`: `#0d0d10` (recessed rail & inspector)
- `--bg-surface`: `#121216` (sculptural composer, popovers, modals)
- `--bg-elevated`: `#18181d` (user message pill, hover fills, active items)
- `--bg-code`: `#0e0e12` (code block interior)
- `--bg-hover`: `rgba(255, 255, 255, 0.055)`
- `--bg-active`: `rgba(255, 255, 255, 0.095)`
- `--border-subtle`: `rgba(255, 255, 255, 0.065)`
- `--border-default`: `rgba(255, 255, 255, 0.11)`
- `--border-strong`: `rgba(255, 255, 255, 0.22)`
- `--specular-top`: `inset 0 1px 0 rgba(255, 255, 255, 0.075)` (Apple Pro top-edge hairline)
- `--fg-primary`: `#f4f4f5` (titanium white, >16:1)
- `--fg-secondary`: `#a1a1aa` (>7:1)
- `--fg-muted`: `#71717a` (≥4.6:1)
- `--btn-primary-bg`: `#f4f4f5` · `--btn-primary-fg`: `#09090b` (monochrome titanium primary action)
- `--accent`: `#d9a457` (surgical warm amber — active dot, caret, selected check, streaming pulse ONLY)
- `--accent-soft`: `rgba(217, 164, 87, 0.14)`
- `--success`: `#4ade80` · `--warning`: `#e5b567` · `--danger`: `#ef6b6b` · `--danger-soft`: `rgba(239, 107, 107, 0.12)`
- `--shadow-composer`: `0 18px 48px rgba(0, 0, 0, 0.55), 0 2px 8px rgba(0, 0, 0, 0.35)`
- `--shadow-popover`: `0 20px 56px rgba(0, 0, 0, 0.68), 0 0 0 1px rgba(255, 255, 255, 0.08)`

### Light Theme — Warm Titanium Paper (`[data-theme="light"]`)
- `--bg-canvas`: `#f7f6f3`
- `--bg-rail`: `#f0efe9`
- `--bg-surface`: `#ffffff`
- `--bg-elevated`: `#eceae3`
- `--bg-code`: `#f2f1ec`
- `--bg-hover`: `rgba(24, 24, 27, 0.05)`
- `--bg-active`: `rgba(24, 24, 27, 0.09)`
- `--border-subtle`: `rgba(24, 24, 27, 0.075)`
- `--border-default`: `rgba(24, 24, 27, 0.13)`
- `--border-strong`: `rgba(24, 24, 27, 0.24)`
- `--specular-top`: `inset 0 1px 0 rgba(255, 255, 255, 0.85)`
- `--fg-primary`: `#141416` (>15:1)
- `--fg-secondary`: `#52525b` (>7:1)
- `--fg-muted`: `#6e6e77` (≥4.7:1)
- `--btn-primary-bg`: `#141416` · `--btn-primary-fg`: `#fafafa`
- `--accent`: `#b47b2b` (deep warm amber, ≥4.5:1 on white)
- `--accent-soft`: `rgba(180, 123, 43, 0.11)`
- `--success`: `#15803d` · `--warning`: `#b45309` · `--danger`: `#dc2626` · `--danger-soft`: `rgba(220, 38, 38, 0.09)`
- `--shadow-composer`: `0 12px 32px rgba(20, 20, 22, 0.08), 0 1px 3px rgba(20, 20, 22, 0.05)`
- `--shadow-popover`: `0 18px 44px rgba(20, 20, 22, 0.14), 0 0 0 1px rgba(20, 20, 22, 0.08)`

## 3. Typography & Motion (Zero Remote Fonts, Zero Idle Animations)
- `--font-sans`: `system-ui, -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", "Inter", sans-serif`
- `--font-mono`: `ui-monospace, "SF Mono", "JetBrains Mono", Menlo, Consolas, monospace`
- Fixed `rem` scale: `15px` body prose (`line-height: 1.65`, `max-width: 72ch`), `2rem` quiet empty wordmark (`letter-spacing: -0.035em`, `font-weight: 500`), `12px` labels/metadata (`tabular-nums`).
- Motion: `120ms` / `180ms` `cubic-bezier(0.2, 0, 0, 1)`. Full `prefers-reduced-motion: reduce` override. Idle UI is 100% static.

## 4. Security & Functional Invariants (Preserved 100%)
- Strict DOM XSS sanitizer (`sanitizeHtml`) stripping scripts, iframes, `on*`, `javascript:`, and untrusted Alpine directives (`x-*`/`@*`/`:*`).
- Zero Google Fonts; zero polling in Performance Observatory; explicit `Unavailable (not exposed by gateway)` for hardware metrics; zero-CLS connection banner (`180ms` grace timer); Arena explicit concurrent-inference Resource Admission Guard (default OFF).
