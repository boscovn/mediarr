{ self, inputs, ... }:
{
  perSystem =
    {
      config,
      pkgs,
      lib,
      mediarrNix,
      ...
    }:
    {
      devShells.default = inputs.devenv.lib.mkShell {
        inherit inputs pkgs;
        modules = [
          {
            devenv.root =
              let
                r = builtins.getEnv "PWD";
              in
              if r != "" then r else toString self;

            # Work around upstream devenv referencing nixpkgs' renamed `mold-wrapped`.
            overlays = [
              (_final: prev: {
                mold-wrapped = prev.mold;
              })
            ];

            packages =
              with pkgs;
              [
                tailwindcss_4
                topcoat-cli
                sqlite
                pkg-config
                git
                mdbook
                cargo-nextest
                cargo-deny
                cargo-release
                shellcheck
                skopeo
                tack
              ]
              ++ [
                config.treefmt.build.wrapper
              ];

            git-hooks.hooks = {
              treefmt = {
                enable = true;
                package = config.treefmt.build.wrapper;
              };
              check-merge-conflicts.enable = true;
              check-toml.enable = true;
              check-yaml.enable = true;
              end-of-file-fixer = {
                enable = true;
                excludes = [
                  ".*\\.lock$"
                  "^\\.tack/"
                ];
              };
              trim-trailing-whitespace = {
                enable = true;
                excludes = [
                  ".*\\.lock$"
                  "^\\.tack/"
                ];
              };
              shellcheck.enable = true;
              ripsecrets.enable = true;
              clippy = {
                enable = true;
                stages = [ "pre-push" ];
                settings = {
                  denyWarnings = true;
                  extraArgs = "--workspace --all-targets --locked";
                };
              };
            };

            languages.rust = {
              enable = true;
              toolchainFile = ../rust-toolchain.toml;
              mold.enable = pkgs.stdenv.hostPlatform.isLinux;
            };

            env = {
              RUST_LOG = "mediarr=debug,topcoat=info,sqlx=warn";
              TAILWIND_CLI = lib.getExe pkgs.tailwindcss_4;
              ICONIFY_CACHE_DIR = "${mediarrNix.iconifyCache}";
              TOPCOAT_SRC = "${inputs.topcoat}";
            };

            processes = {
              qbittorrent.exec = ''
                set -euo pipefail
                mkdir -p "$DEVENV_STATE/qbittorrent/qBittorrent/config" "$DEVENV_ROOT/data/downloads"
                CONF="$DEVENV_STATE/qbittorrent/qBittorrent/config/qBittorrent.conf"
                if [ ! -f "$CONF" ]; then
                  cat > "$CONF" <<EOF
                [LegalNotice]
                Accepted=true

                [BitTorrent]
                Session\DefaultSavePath=$DEVENV_ROOT/data/downloads

                [Preferences]
                Downloads\SavePath=$DEVENV_ROOT/data/downloads
                WebUI\Address=127.0.0.1
                WebUI\Port=8080
                WebUI\Username=admin
                WebUI\Password_PBKDF2="@ByteArray(bWVkaWFycl9kZXZfc2FsdA==:ToC+uOejrOxHmDhObuhWusBX36YMSli5WxQIkDtdykrG1j5YIR8JAij0FqIh4aXaR7xRcEVddwyiVyI2D3PwaA==)"
                EOF
                fi
                exec ${lib.getExe pkgs.qbittorrent-nox} \
                  --profile="$DEVENV_STATE/qbittorrent" \
                  --webui-port=8080 \
                  --confirm-legal-notice
              '';
            };

            scripts = {
              dev.exec = ''
                exec topcoat dev "$@"
              '';

              bundle-release.exec = ''
                set -euo pipefail
                cargo build --release --locked
                topcoat asset bundle --release
              '';

              check.exec = ''
                set -euo pipefail
                echo "==> Formatting (treefmt)"
                treefmt --fail-on-change
                echo "==> Clippy"
                cargo clippy --workspace --all-targets --locked -- -D warnings
                echo "==> Tests (nextest)"
                cargo nextest run --locked
                echo "==> Supply-chain (cargo-deny)"
                cargo deny check
                echo "==> Docs (mdbook)"
                mdbook build docs
                echo "==> ShellCheck"
                shellcheck scripts/*.sh
                echo "==> Nix Flake (eval)"
                nix flake check --no-build
                echo "All checks passed!"
              '';

              bootstrap-dev.exec = ''
                set -euo pipefail
                mkdir -p data/downloads data/movies data/tv
                if [ ! -f config.toml ]; then
                  cp config.example.toml config.toml
                  echo "Created config.toml from config.example.toml — fill in your API keys before running dev."
                else
                  echo "config.toml already exists (leaving untouched)."
                fi
              '';

              docs-serve.exec = ''
                exec mdbook serve docs --port 3001 "$@"
              '';

              db-reset.exec = ''
                set -euo pipefail
                rm -f data/mediarr.db data/mediarr.db-shm data/mediarr.db-wal data/mediarr.db-journal
                echo "Removed local SQLite database files under data/."
              '';

              test-release.exec = ''
                set -euo pipefail
                echo "==> Building static release tarball"
                nix build --accept-flake-config .#release-tarball -o result-tarball
                ls -lh result-tarball/
                echo "==> Building OCI container image"
                nix build --accept-flake-config .#docker-image -o result-docker
                skopeo inspect docker-archive:./result-docker
                echo "Release artifacts ready: ./result-tarball and ./result-docker"
              '';

              release.exec = ''
                set -euo pipefail
                if [ $# -eq 0 ] || [ "$1" = "-h" ] || [ "$1" = "--help" ]; then
                  cat <<'EOF'
                Usage: release <level|version> [cargo-release flags...]

                Preview (dry-run by default):
                  release release        # promote pre-release (0.1.4-rc.1 -> 0.1.4)
                  release patch          # bump patch (0.1.4 -> 0.1.5)
                  release minor          # bump minor (0.1.4 -> 0.2.0)
                  release rc             # bump/start pre-release (0.1.4-rc.1 -> 0.1.4-rc.2)
                  release 0.2.0          # set an explicit version

                Execute (bumps Cargo.toml, Cargo.lock, docs/, commits, tags vX.Y.Z, and pushes):
                  release release --execute
                  release release --execute --no-push   # commit and tag locally without pushing
                EOF
                  exit 0
                fi
                exec cargo release "$@"
              '';
            };

            enterShell = ''
              if [ -n "''${DEVENV_ROOT:-}" ] && [ -w "$DEVENV_ROOT" ]; then
                mkdir -p "$DEVENV_ROOT/.agents/upstream"
                ln -sfn "${inputs.topcoat}" "$DEVENV_ROOT/.agents/upstream/topcoat"
              fi
              echo "Mediarr dev shell ready ($(rustc --version), topcoat ${pkgs.topcoat-cli.version}, tailwindcss ${pkgs.tailwindcss_4.version}, tack ${pkgs.tack.version})"
              echo "Services: devenv up (starts qBittorrent on :8080)"
              echo "Commands: dev | check | bootstrap-dev | docs-serve | db-reset | bundle-release | test-release | release | treefmt | tack"
            '';
          }
        ];
      };
    };
}
