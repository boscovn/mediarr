{
  pkgs,
  lib,
  ...
}:

{
  packages = with pkgs; [
    tailwindcss_4
    topcoat-cli
    sqlite
    pkg-config
    openssl
    git
    mdbook
    cargo-nextest
    cargo-deny
    act
  ];

  treefmt = {
    enable = true;
    config = {
      programs = {
        nixfmt.enable = true;
        taplo.enable = true;
        shfmt.enable = true;
        yamlfmt.enable = true;
      };
      settings.formatter.topcoat = {
        command = lib.getExe pkgs.topcoat-cli;
        options = [
          "fmt"
          "--rustfmt"
        ];
        includes = [ "*.rs" ];
      };
    };
  };

  git-hooks.hooks = {
    treefmt.enable = true;
    check-merge-conflicts.enable = true;
    check-toml.enable = true;
    check-yaml.enable = true;
    end-of-file-fixer = {
      enable = true;
      excludes = [ ".*\\.lock$" ];
    };
    trim-trailing-whitespace = {
      enable = true;
      excludes = [ ".*\\.lock$" ];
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
    toolchainFile = ./rust-toolchain.toml;
    mold.enable = pkgs.stdenv.isLinux;
  };

  env = {
    RUST_LOG = "mediarr=debug,topcoat=info,sqlx=warn";
    TAILWIND_CLI = lib.getExe pkgs.tailwindcss_4;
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
      exec act workflow_dispatch \
        -W .github/workflows/release.yml \
        -j build-binaries \
        --matrix target:x86_64-unknown-linux-musl \
        -P ubuntu-24.04=catthehacker/ubuntu:act-24.04 \
        --input tag=v0.0.0-local \
        "$@"
    '';
  };

  enterShell = ''
    echo "Mediarr dev shell ready ($(rustc --version), topcoat ${pkgs.topcoat-cli.version}, tailwindcss ${pkgs.tailwindcss_4.version})"
    echo "Services: devenv up (starts qBittorrent on :8080)"
    echo "Commands: dev | check | bootstrap-dev | docs-serve | db-reset | bundle-release | test-release | treefmt"
  '';
}
