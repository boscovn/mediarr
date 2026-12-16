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
  };

  languages.rust = {
    enable = true;
    channel = "stable";
    components = [
      "rustc"
      "cargo"
      "clippy"
      "rustfmt"
      "rust-analyzer"
    ];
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
      cargo build --release
      topcoat asset bundle --release
    '';
  };

  enterShell = ''
    echo "Mediarr dev shell ready ($(rustc --version), topcoat ${pkgs.topcoat-cli.version}, tailwindcss ${pkgs.tailwindcss_4.version})"
    echo "Services: devenv up (starts qBittorrent on :8080)"
    echo "Commands: dev | bundle-release | treefmt | cargo test"
  '';
}
