## Summary

<!-- Briefly explain what this PR changes and why. Keep PRs small and single-purpose. -->

Closes #

## Verification

<!-- Describe how you tested this change (automated tests + any manual UI/integration testing). -->
<!-- For UI changes, screenshots are appreciated! -->

- [ ] `nix fmt` (or `nix develop --impure --command check`)
- [ ] `nix develop --impure --command cargo clippy --all-targets -- -D warnings`
- [ ] `nix develop --impure --command cargo test`
- [ ] Manually tested affected UI/workflows (if applicable)

## AI / Vibecoding Disclosure & Review Checklist

AI-assisted PRs are welcome here — please just confirm you've reviewed and trimmed the output so it's easy to review (see [CONTRIBUTING.md](CONTRIBUTING.md)):

- [ ] This PR was written with AI / coding-agent assistance (check if applicable).
- [ ] I have read the entire diff myself, understand why every change is there, and removed unrelated churn/refactors.
- [ ] I did not edit any existing files under `migrations/` (added a new numbered migration instead, if schema changed).
- [ ] Any new Topcoat `#[shard]` or `#[procedure]` explicitly calls `require_user(cx)` or `require_admin(cx)`.
- [ ] No secrets, `config.toml`, `data/`, or `*.db*` files are included.
- [ ] Updated `config.example.toml` and `docs/` (if configuration or user-facing behavior changed).
