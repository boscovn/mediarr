# Mediarr Plugin Rules

- Always run `cargo` / `clippy` / `test` through `nix develop --impure --command ...` so NixOS Rust, `tailwindcss_4`, `ICONIFY_CACHE_DIR`, and `sqlite` are in scope.
- Never print, echo, or commit secrets from `config.toml` (TMDB API key, Prowlarr API key, qBittorrent password, OIDC `client_secret`).
- Treat existing files under `migrations/` as immutable once merged/applied; always create a new numbered `migrations/NNNN_*.sql` file for schema changes.
- Every Topcoat `#[shard]` and `#[procedure]` must explicitly call `require_user(cx)` or `require_admin(cx)`.
- Preserve the **Editorial Cinema** visual language (warm obsidian `#0b0a09`, cream `#f6f1e7`, amber-gold accents, sticky top navbar) on all UI additions.
- Use the bundled skills in `.agents/plugins/mediarr-dev/skills/` when adding Topcoat routes/shards, external integrations, SQLite migrations, UI views, or debugging the `devenv` stack.
