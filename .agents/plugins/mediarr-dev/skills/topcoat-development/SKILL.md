---
name: topcoat-development
description: >-
  Guide for building and modifying Tokio Topcoat 0.12 SSR pages, layouts,
  components, shards, procedures, module routes, and Tailwind v4 assets in Mediarr.
  Use when adding routes, forms, reactive UI, or debugging Topcoat compiler errors.
---

# Topcoat 0.12 Development in Mediarr

Use this runbook whenever creating or editing routes under `src/app/` or shared components in `src/components/`.

## Procedure

1. **Choose the right primitive**:
   - Full page: `#[page(with(Metadata::new().title("... — Mediarr")))]` in `src/app/...`
   - Mutation/form endpoint: `#[route(POST "./action")]` returning `Result<SeeOther>` (POST/Redirect/GET with `?msg=` or `?err=`)
   - Live server-rerendered UI region: `#[shard]` triggered by `$(signal.get())`
   - Reusable markup: `#[component]` in `src/components/mod.rs` (positional children parameter **must** be `#[default] child: Child<'_>`)

2. **Enforce auth explicitly**:
   - Call `let user = require_user(cx).await?;` or `let admin = require_admin(cx).await?;` at the top of every protected `#[page]`, `#[route]`, `#[shard]`, and `#[procedure]`.
   - Never rely on parent page/layout guards for shards or procedures.

3. **Register new modules**:
   - Declare new route submodules with `pub mod <name>;` in their parent module (`src/app.rs`, `src/app/admin.rs`, etc.). `module_router!()` derives URLs from the module tree automatically.
   - For path parameters, use `module_param!(pub param_name: T else bad_request);` in `src/app/<parent>/<param_name>.rs`.

4. **Check Topcoat 0.12 idioms**:
   - See [references/topcoat-0.12-cheatsheet.md](./references/topcoat-0.12-cheatsheet.md) for `href!`, `query_params`, `Signal<T>`, `view!`, `anyhow` conversion, and `AssetBundle` rules.

5. **Verify**:
   ```bash
   nix develop --impure --command bash -c "cargo clippy --all-targets -- -D warnings && cargo test"
   ```
   When adding new pages or auth guards, add a smoke check in `tests/web_tests.rs`.
