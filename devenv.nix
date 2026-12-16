{
  pkgs,
  lib,
  config,
  inputs,
  ...
}:

{
  packages = with pkgs; [
    tailwindcss_4
    sqlite
    pkg-config
    openssl
    git
    mdbook
  ];
  treefmt = {
    enable = true;
    config.programs = {
      nixfmt.enable = true;
    };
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
    TAILWIND_CLI = "${pkgs.tailwindcss_4}/bin/tailwindcss";
  };

  processes = {
    qbittorrent.exec = ''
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
            exec ${pkgs.qbittorrent-nox}/bin/qbittorrent-nox \
              --profile="$DEVENV_STATE/qbittorrent" \
              --webui-port=8080 \
              --confirm-legal-notice
    '';
  };

  scripts = {
    setup-topcoat.exec = ''
      if ! command -v topcoat >/dev/null 2>&1; then
        echo "Installing latest topcoat-cli..."
        cargo install topcoat-cli --locked
      else
        echo "topcoat-cli already installed: $(topcoat --version)"
      fi
    '';

    dev.exec = ''
      setup-topcoat
      exec topcoat dev "$@"
    '';

    bundle-release.exec = ''
      setup-topcoat
      cargo build --release
      topcoat asset bundle --release
    '';

    fmt-all.exec = ''
      cargo fmt
      if command -v topcoat >/dev/null 2>&1; then
        topcoat fmt
      fi
    '';
  };

  enterShell = ''
    echo "Mediarr dev shell ready ($(rustc --version), $(tailwindcss --help 2>&1 | head -n 1))"
    echo "Services: devenv up (starts qBittorrent on :8080)"
    echo "Commands: dev | bundle-release | fmt-all | setup-topcoat | cargo test"
  '';
}
