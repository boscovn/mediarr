---
name: sqlite-migration
description: >-
  Runbook for evolving Mediarr's SQLite schema and sqlx 0.9 repositories safely.
  Use when adding tables, columns, indexes, or queries under migrations/ and src/db/.
---

# SQLite Migrations & SQLx 0.9 Queries

Use this skill whenever modifying Mediarr's SQLite schema or database queries.

## Rules & Procedure

1. **Never modify existing applied migrations**:
   - Files in `migrations/` (`0001_initial.sql`, `0002_oidc.sql`, `0003_episode_requests.sql`, ...) are checksum-verified by `sqlx::migrate!("./migrations")`.
   - Always create a new monotonically numbered file, e.g. `migrations/0004_<descriptive_name>.sql`.
   - Use SQLite-compatible DDL (`INTEGER PRIMARY KEY AUTOINCREMENT`, `TEXT`, `REAL`, `REFERENCES ... ON DELETE CASCADE`, ISO-8601 UTC timestamps via `strftime('%Y-%m-%dT%H:%M:%SZ', 'now')`).

2. **Follow SQLx 0.9 `SqlSafeStr` rules**:
   - Static queries must pass `&'static str` literals to `sqlx::query`, `sqlx::query_as`, or `sqlx::query_scalar`.
   - Dynamic `WHERE` / `IN (...)` queries must use `sqlx::QueryBuilder<Sqlite>` with `.push_bind(...)` — never pass a formatted `String` to `sqlx::query`.

3. **Keep `RETURNING` and `FromRow` structs synchronized**:
   - Whenever you add a column to a table, update the corresponding `#[derive(FromRow)]` struct and **every** `SELECT` / `RETURNING` column list in `src/db/<module>.rs`.

4. **Test against in-memory SQLite**:
   - `mediarr::db::connect_in_memory()` runs all migrations automatically with `foreign_keys(true)`.
   - Add a test in `tests/core_tests.rs` exercising the new columns/queries.
   - Verify with:
     ```bash
     nix develop --impure --command bash -c "cargo clippy --all-targets -- -D warnings && cargo test"
     ```
   - Optional: inspect the live `./data/mediarr.db` schema via the `sqlite` MCP server or `nix develop --impure --command sqlite3 ./data/mediarr.db ".schema"`.
