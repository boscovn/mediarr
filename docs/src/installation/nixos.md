# NixOS & Flakes

Mediarr ships with a self-contained `flake.nix` providing both the `mediarr` package (with offline-bundled Topcoat CSS/JS assets under `$out/share/mediarr/assets`) and a hardened `services.mediarr` NixOS module.

## Adding the Flake Input

In your NixOS `flake.nix`:

```nix
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    mediarr = {
      url = "github:boscovn/mediarr";
      inputs.nixpkgs.follows = "nixpkgs";
    };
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

## Enabling `services.mediarr`

### Option A: Secret-safe `configFile` (Recommended with `sops-nix` or `agenix`)

Values placed in `services.mediarr.settings` are written to `/nix/store` (world-readable). For production hosts with TMDB, Prowlarr, qBittorrent, OIDC, or Jellyfin credentials, render `config.toml` with `sops-nix` or `agenix` and point `configFile` to the secret path:

```nix
services.mediarr = {
  enable = true;
  configFile = config.sops.templates."mediarr.toml".path;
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

## Module Options

| Option | Default | Description |
| --- | --- | --- |
| `services.mediarr.enable` | `false` | Enable the Mediarr systemd service. |
| `services.mediarr.package` | Flake `mediarr` | Package providing `mediarr` and bundled assets. |
| `services.mediarr.user` / `group` | `"mediarr"` | Dedicated system user and group. |
| `services.mediarr.dataDir` | `"/var/lib/mediarr"` | State directory for SQLite and local state. |
| `services.mediarr.configFile` | `null` | External `config.toml` path (overrides `settings`). |
| `services.mediarr.settings` | `{}` | Declarative TOML settings generated into the store. |
| `services.mediarr.environmentFile` | `null` | Optional systemd `EnvironmentFile`. |
| `services.mediarr.openFirewall` | `false` | Open the configured TCP port in the firewall. |

The systemd service automatically runs `mediarr --check-config` in `ExecStartPre`, creates `/var/lib/mediarr` (`StateDirectory`) and `/run/mediarr` (`RuntimeDirectory`), and grants `ReadWritePaths` to `dataDir` and configured media/download directories.
