# NixOS & Flakes

Mediarr ships with a self-contained `flake.nix` providing both the `mediarr` package (with offline-bundled Topcoat CSS/JS assets under `$out/share/mediarr/assets`) and a hardened `services.mediarr` NixOS module.

## Adding the Flake Input

In your NixOS `flake.nix`:

```nix
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    mediarr.url = "github:boscovn/mediarr";
  };

  outputs = { self, nixpkgs, mediarr, ... }: {
    nixosConfigurations.myhost = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        mediarr.nixosModules.default
        ./configuration.nix
      ];
    };
  };
}
```

## Binary Cache (Cachix)

Prebuilt `x86_64-linux` and `aarch64-linux` binaries are published to Cachix:

- **Substituter URL**: `https://mediarr.cachix.org`
- **Public key**: `mediarr.cachix.org-1:3rPq+TKsHDcHyyIw6VPfTIy1z6UQ+mgijw89PsSLyg4=`

Add it to your NixOS configuration to skip compiling Rust from source during `nixos-rebuild`:

```nix
nix.settings = {
  extra-substituters = [ "https://mediarr.cachix.org" ];
  extra-trusted-public-keys = [
    "mediarr.cachix.org-1:3rPq+TKsHDcHyyIw6VPfTIy1z6UQ+mgijw89PsSLyg4="
  ];
};
```

For standalone Nix (non-NixOS) or one-off flake commands, configure it via `cachix use mediarr`, add the keys to `~/.config/nix/nix.conf`, or pass `--accept-flake-config` (the cache is already declared in `flake.nix`'s `nixConfig`):

```ini
extra-substituters = https://mediarr.cachix.org
extra-trusted-public-keys = mediarr.cachix.org-1:3rPq+TKsHDcHyyIw6VPfTIy1z6UQ+mgijw89PsSLyg4=
```

## Enabling `services.mediarr`

### Option A: Secret-safe `configFile` (Recommended with `sops-nix` or `agenix`)

Values placed in `services.mediarr.settings` are written to `/nix/store` (world-readable). For production hosts with TMDB, Prowlarr, qBittorrent, OIDC, or Jellyfin credentials, render `config.toml` with `sops-nix` or `agenix` and point `configFile` to the secret path:

```nix
services.mediarr = {
  enable = true;
  configFile = config.sops.templates."mediarr.toml".path;
  readWritePaths = [ "/srv/media" ];
};
```

### Option B: Declarative `settings`

```nix
services.mediarr = {
  enable = true;
  openFirewall = false; # set true only if exposing TCP directly
  settings = {
    server = {
      unix_socket = "/run/mediarr/mediarr.sock";
      unix_socket_mode = "0660";
      base_url = "https://mediarr.example.com";
    };
    auth = {
      secure_cookies = true;
    };
    media = {
      movie_directory = "/srv/media/movies";
      tv_directory = "/srv/media/tv";
      download_directory = "/srv/downloads";
    };
  };
};
```

### Proxying the Unix Domain Socket with Nginx

When listening on `/run/mediarr/mediarr.sock` (`unix_socket_mode = "0660"`), add `nginx` to the `mediarr` group so it can connect through `/run/mediarr` (`0750`):

```nix
users.users.nginx.extraGroups = [ "mediarr" ];

services.nginx.virtualHosts."mediarr.example.com" = {
  forceSSL = true;
  enableACME = true;
  locations."/" = {
    proxyPass = "http://unix:/run/mediarr/mediarr.sock";
    extraConfig = ''
      proxy_set_header Host $host;
      proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
      proxy_set_header X-Forwarded-Proto $scheme;
    '';
  };
};
```

## Module Options

| Option | Default | Description |
| --- | --- | --- |
| `services.mediarr.enable` | `false` | Enable the Mediarr systemd service. |
| `services.mediarr.package` | Flake `mediarr` | Package providing `mediarr` and bundled assets. |
| `services.mediarr.user` / `group` | `"mediarr"` | Dedicated system user and group. |
| `services.mediarr.dataDir` | `"/var/lib/mediarr"` | State directory for SQLite and local state. |
| `services.mediarr.configFile` | `null` | External `config.toml` path (overrides `settings`). |
| `services.mediarr.readWritePaths` | `[]` | Extra directories writable under `ProtectSystem = "strict"` (useful with `configFile`). |
| `services.mediarr.settings` | `{}` | Declarative TOML settings generated into the store. |
| `services.mediarr.environmentFile` | `null` | Optional systemd `EnvironmentFile`. |
| `services.mediarr.openFirewall` | `false` | Open the configured TCP port in the firewall. |

The systemd service automatically runs `mediarr --check-config` in `ExecStartPre`, creates `dataDir` (via `StateDirectory` or `systemd-tmpfiles`) and `/run/mediarr` (`RuntimeDirectory`), and grants `ReadWritePaths` to `dataDir`, configured media/download directories, and `readWritePaths`.

## Flake Outputs

| Output | Description |
| --- | --- |
| `packages.<system>.mediarr` (`default`) | Mediarr binary + bundled Topcoat assets under `$out/share/mediarr/assets`. |
| `packages.<system>.mediarr-static` | Statically linked `musl` binary + bundled assets. |
| `packages.<system>.release-tarball` | Standalone `.tar.gz` release archive + `.sha256` checksum. |
| `packages.<system>.docker-image` | Reproducible minimal OCI container image (`docker load < result`). |
| `packages.<system>.docs` | Static mdBook documentation site. |
| `packages.<system>.nixos-module-test` | End-to-end two-node NixOS VM integration test (TCP settings + UDS/`configFile`/Nginx). |
