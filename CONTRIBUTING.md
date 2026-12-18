# Contributing to Mediarr

Thanks for your interest in contributing to **Mediarr**!

Mediarr is a personal, **vibecoded (AI-assisted)** project. Because of that, **AI-assisted and vibecoded contributions are welcome here** — we do not ban AI tools. However, reviewing large, unverified, AI-generated diffs is the fastest way to burn out a solo maintainer.

This policy exists to keep contributing pleasant for you and sustainable for the project.

---

## 1. Open an Issue First (for Non-Trivial Changes)

- **Small bug fixes, typos, and doc improvements** can go straight to a pull request.
- **New features, architectural changes, or anything touching multiple subsystems** should start with a [Feature Request](.github/ISSUE_TEMPLATE/feature_request.yml) or [Bug Report](.github/ISSUE_TEMPLATE/bug_report.yml) first.

Before writing code, check that your idea fits Mediarr's core constraints:

- **Declarative `config.toml` only** — no Radarr/Sonarr-style UI-mutated integration settings.
- **Torrent-only** — Prowlarr queries strictly filter `protocol == "torrent"` (no Usenet/NZB).
- **Single-binary, embedded SQLite, pure SSR** — no external database servers (e.g., PostgreSQL) and no SPA/Wasm frontend frameworks.

Unsolicited large PRs that don't match these principles or weren't discussed beforehand may be closed without review.

---

## 2. Ground Rules for Vibecoded / AI-Assisted PRs

If you use an LLM or coding agent to write your PR (which is totally fine!), please follow these rules so review stays lightweight:

1. **Keep PRs small and single-purpose.**
   Fix one bug or implement one focused feature per PR. Avoid multi-thousand-line "everything at once" PRs. If a feature is big, break it into small, reviewable steps agreed on in an issue.
2. **No drive-by refactors or churn.**
   Don't let your agent reformat unrelated files, rewrite working modules, or add speculative abstractions outside the scope of your change.
3. **Read and own your diff.**
   Review every line your agent generated before opening the PR. You should understand *what* changed and *why*, and be able to answer review questions in your own words (please don't paste raw LLM walls of text into review threads).
4. **Disclose AI assistance.**
   Check the AI-assistance box in the PR template and briefly note what was tested by hand vs. automated tests.
5. **Do not offload debugging to the maintainer.**
   Make sure the PR builds, passes Clippy with zero warnings, and passes the full test suite *before* asking for review. Include targeted unit or integration tests for new logic or bug fixes.

---

## 3. Repository Guardrails

Please make sure your PR respects these project invariants:

- **Migrations are immutable:** Never modify an existing file under `migrations/`. Always add a new numbered `migrations/NNNN_description.sql` file.
- **Auth guards on every shard & procedure:** Topcoat `#[shard]` and `#[procedure]` handlers bypass page/layout guards — every single one must explicitly call `require_user(cx)` or `require_admin(cx)`.
- **Keep config & docs in sync:** If you add or change a `config.toml` option, update `config.example.toml` and the relevant page under `docs/src/`.
- **Never commit secrets or local state:** Do not commit `config.toml`, API keys, `data/`, `*.db*`, `/assets`, or `/target`.

---

## 4. Local Development & Verification

Mediarr uses **Nix Flakes + [`tack`](https://github.com/manic-systems/tack) + [`devenv.sh`](https://devenv.sh/)** so Rust (`rust-toolchain.toml`), Tailwind CSS v4, SQLite, and Iconify icons match CI. Run checks inside the dev shell:

```bash
# Run the full local verification suite (treefmt, clippy, nextest, cargo-deny, mdbook, nix flake check)
nix develop --impure --command check

# Or run individual commands:
nix fmt
nix develop --impure --command cargo clippy --all-targets -- -D warnings
nix develop --impure --command cargo test
```

Additional convenience scripts inside the dev shell: `bootstrap-dev` (creates `config.toml` and `data/` dirs), `docs-serve` (live mdBook preview on `:3001`), and `db-reset` (clears local `data/mediarr.db*`).

For UI changes, run the dev server (`nix develop --impure --command dev`) and verify the affected pages in a browser (both desktop and mobile widths if layout changed). Screenshots in the PR description are always appreciated.

---

## 5. Maintenance Expectations

Mediarr is maintained on a best-effort basis in spare time. To keep maintenance sustainable:

- PRs that fail CI, skip the PR template, contain unreviewed AI slop, or require extensive back-and-forth to untangle may be closed with a brief note rather than endlessly iterated on.
- Closing a PR isn't personal — you're always welcome to reopen a cleaner, smaller version later.

Thank you for helping keep Mediarr lean, readable, and fun to work on!
