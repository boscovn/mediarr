---
name: editorial-cinema-ui
description: >-
  Design system guide for Mediarr's Editorial Cinema aesthetic. Use when creating
  or styling pages, cards, tables, modals, badges, or forms in styles.css,
  src/components/, and src/app/.
---

# Editorial Cinema UI Design System

Mediarr intentionally avoids the generic blue/indigo-slate left-sidebar *arr/MediaManager aesthetic. Keep all UI changes cohesive with this design language.

## Tokens (`styles.css`)
- **Canvas & Surfaces**:
  - `bg-obsidian-950` (`#0b0a09`) — page canvas (with warm overhead radial theater spotlight in `styles.css`)
  - `bg-obsidian-900` (`#13110f`) — primary section cards, modals, tables
  - `bg-obsidian-850` (`#1a1714`) — inputs, nested tiles, hover rows
  - `bg-obsidian-800` (`#231f1b`) — pills, subtle dividers, empty tracks
- **Borders**: Hairline warm stone (`border-stone-800/80`, hover `border-amber-400/40` or `border-stone-700`).
- **Typography**:
  - Display headings: `font-display text-cream-100` (warm serif `#f6f1e7`)
  - Section eyebrows: `text-[11px] font-semibold uppercase tracking-[0.22em] text-amber-400`
  - Body text: `text-stone-200` / `text-stone-300`, muted copy `text-stone-400` / `text-stone-500`
  - Technical metadata (years, ratings, `S01E02`, sizes, scores, paths): `font-mono`
- **Accents**:
  - Primary CTA: `rounded-full bg-amber-400 px-5 py-2 text-sm font-semibold text-obsidian-950 shadow-lg shadow-amber-950/40 transition hover:bg-amber-300`
  - Secondary CTA: `rounded-full border border-stone-700 bg-obsidian-900 px-4 py-2 text-xs font-semibold text-stone-200 hover:border-amber-400/50 hover:text-amber-200`
  - Destructive CTA: `rounded-full border border-rose-500/35 bg-rose-950/30 text-rose-300 hover:bg-rose-950/60`

## Layout & Component Patterns
- **Navigation**: Sticky translucent top navbar inside `app_shell` (`src/components/mod.rs`) — **never re-introduce a left sidebar**.
- **Media Cards**: Frameless `aspect-[2/3]` rounded posters (`rounded-xl ring-1 ring-white/10`), smooth zoom on hover, dark bottom vignette scrim, rating chip bottom-right, title + year cleanly underneath.
- **Detail & Discover Heroes**: `rounded-3xl` full-bleed backdrop image with dual `bg-gradient-to-r` + `bg-gradient-to-t` obsidian vignettes so cream text always has crisp contrast.
- **Status Pills**: Always reuse `status_badge(status: ...)` (compact glowing dot + label).
- **Tailwind v4 Class Scanning**: Tailwind scans literal class names in `src/**/*.rs` (`@source "./src/**/*.rs"` in `styles.css`). Never construct Tailwind class names dynamically at runtime via `format!`.
