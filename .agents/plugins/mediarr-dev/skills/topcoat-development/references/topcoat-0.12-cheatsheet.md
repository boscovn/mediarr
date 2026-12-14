# Topcoat 0.12.1 Cheatsheet (Mediarr-Specific)

## Signatures & Imports
- `cx: &Cx` is always the first parameter on `#[page]`, `#[layout]`, `#[component]`, `#[shard]`, `#[route]`, and `#[memoize]`.
- `use topcoat::router::{href, module_param, page, query_params, route};` — `query_params` is both the attribute macro and the extractor function (`query_params::<MyQuery>(cx)`), NOT a submodule.
- Start a custom `TcpListener` server with `topcoat::serve(listener, router)` (re-exported at crate root, not `topcoat::router::serve`).
- Convert `anyhow::Error` via `.map_err(topcoat::Error::from_anyhow)?`.
- `topcoat::router::error::forbidden()` takes 0 arguments.

## `view!` Macro Rules
- Keep a **single `view! { ... }` return expression** per function; move `if`/`match` branches inside `view!` so all paths share one concrete `impl View` type.
- Void tags (`<input>`, `<img>`, `<meta>`, `<link>`, `<br>`) must **not** have closing slashes or closing tags.
- Boolean attributes: `disabled=(bool)`, `checked=(bool)`, `selected=(bool)`, `required=(true)`.
- Bind temporary formatted strings before passing `&str` props to components:
  ```rust
  let err_text = format!("Failed: {err}");
  alert_box(kind: "error", message: &err_text)
  ```
- Composed classes: `class=(class!("base", "on" if cond else "off"))`.
- Iconify icons: `topcoat::icon::iconify::include!("lucide");` generates a private `mod lucide` in the declaring scope — invoke with `icon(data: lucide::FILM)`.

## `href!` & `module_param!`
- Inside the declaring module or its direct parent, use `href!(page, tmdb_id: id)`.
- From any other module, qualify the parameter path:
  ```rust
  href!(crate::app::movie::tmdb_id::page, crate::app::movie::tmdb_id::tmdb_id: id)
  ```
- Different `href!` targets have distinct Rust types; call `.resolve(cx)` to unify them into `String` across `if`/`match` arms.

## Signals & Shards
- `Signal<T>` is `Clone` (not `Copy`). Clone when sharing a handle with a child `#[shard]` and another expression: `search_season: search_season.clone()`.
- Inside `$(...)` reactive expressions, unsuffixed integer literals default to `usize`. Suffix `i32` explicitly: `search_episode.set(0i32)`.
- Multi-checkbox HTML forms with repeated keys (e.g. `season=1&season=2&episode=1:3`): extract `raw: topcoat::router::request::Bytes` instead of `Form<T>` and parse `&`-delimited pairs cleanly.

## Assets & Testing on NixOS
- `build.rs` sets `BuildConfig::new().input("styles.css").executable(TAILWIND_CLI)` so Nix `tailwindcss_4` runs instead of downloading an FHS binary.
- `src/app.rs` wraps `tailwind::stylesheet!()` and `topcoat::runtime::script()` behind `AssetsEnabled(bool)` so `tests/web_tests.rs` can run `build_router(state, None)` without needing a pre-bundled `assets/` directory.
- For browser runs with CSS + JS runtime, always use `dev` (`topcoat dev`) or `bundle-release` (`topcoat asset bundle --release`).
