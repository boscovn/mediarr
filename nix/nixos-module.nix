flake:
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.services.mediarr;
  tomlFormat = pkgs.formats.toml { };

  defaultSettings = {
    server = {
      host = "127.0.0.1";
      port = 3000;
    };
    database = {
      path = "${cfg.dataDir}/mediarr.db";
    };
  };

  mergedSettings = lib.recursiveUpdate defaultSettings cfg.settings;
  generatedConfig = tomlFormat.generate "mediarr.toml" mergedSettings;
  effectiveConfigFile = if cfg.configFile != null then cfg.configFile else generatedConfig;

  unixSocket = mergedSettings.server.unix_socket or null;
  usesUnixSocket = unixSocket != null && unixSocket != "";
  listenPort = mergedSettings.server.port or 3000;

  mediaPaths = lib.filter (p: p != null && p != "") [
    (mergedSettings.media.movie_directory or null)
    (mergedSettings.media.tv_directory or null)
    (mergedSettings.media.download_directory or null)
  ];
in
{
  options.services.mediarr = {
    enable = lib.mkEnableOption "Mediarr self-hosted media manager and request portal";

    package = lib.mkOption {
      type = lib.types.package;
      default = flake.packages.${pkgs.stdenv.hostPlatform.system}.mediarr;
      defaultText = lib.literalExpression "inputs.mediarr.packages.\${pkgs.stdenv.hostPlatform.system}.mediarr";
      description = "The Mediarr package to use.";
    };

    user = lib.mkOption {
      type = lib.types.str;
      default = "mediarr";
      description = "User account under which Mediarr runs.";
    };

    group = lib.mkOption {
      type = lib.types.str;
      default = "mediarr";
      description = "Group under which Mediarr runs.";
    };

    dataDir = lib.mkOption {
      type = lib.types.path;
      default = "/var/lib/mediarr";
      description = "State directory for Mediarr's SQLite database and local data.";
    };

    configFile = lib.mkOption {
      type = lib.types.nullOr (lib.types.either lib.types.path lib.types.str);
      default = null;
      example = "/run/secrets/mediarr/config.toml";
      description = ''
        Path to an externally managed `config.toml` (for example, rendered via
        `sops-nix` or `agenix` so API keys and passwords stay out of the Nix store).
        When set, `services.mediarr.settings` is ignored for config generation.
      '';
    };

    readWritePaths = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "/srv/media" ];
      description = ''
        Additional directories Mediarr is allowed to write to under
        `ProtectSystem = "strict"` (useful when using `configFile` via
        `sops-nix` or `agenix`, where `settings.media.*` is not used).
      '';
    };

    settings = lib.mkOption {
      type = tomlFormat.type;
      default = { };
      example = lib.literalExpression ''
        {
          server = {
            host = "127.0.0.1";
            port = 3000;
            base_url = "https://mediarr.example.com";
            trusted_proxies = [ "127.0.0.1" "::1" ];
          };
          auth.secure_cookies = true;
          media = {
            movie_directory = "/srv/media/movies";
            tv_directory = "/srv/media/tv";
            download_directory = "/srv/downloads";
          };
        }
      '';
      description = ''
        Declarative TOML configuration for Mediarr. Ignored when `configFile` is set.
        Note: values written here are stored world-readable in `/nix/store`; use
        `configFile` with `sops-nix` or `agenix` to keep secrets out of the Nix store.
      '';
    };

    environmentFile = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "Optional systemd `EnvironmentFile` (e.g. for `RUST_LOG`).";
    };

    openFirewall = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Open the configured TCP port in the NixOS firewall (no-op when using a Unix domain socket).";
    };
  };

  config = lib.mkIf cfg.enable {
    users.users = lib.mkIf (cfg.user == "mediarr") {
      mediarr = {
        isSystemUser = true;
        group = cfg.group;
        home = cfg.dataDir;
        description = "Mediarr media manager service user";
      };
    };

    users.groups = lib.mkIf (cfg.group == "mediarr") {
      mediarr = { };
    };

    networking.firewall.allowedTCPPorts = lib.mkIf (cfg.openFirewall && !usesUnixSocket) [
      listenPort
    ];

    systemd.tmpfiles.rules = lib.mkIf (cfg.dataDir != "/var/lib/mediarr") [
      "d '${cfg.dataDir}' 0750 ${cfg.user} ${cfg.group} -"
    ];

    systemd.services.mediarr = {
      description = "Mediarr self-hosted media manager";
      after = [ "network-online.target" ];
      wants = [ "network-online.target" ];
      wantedBy = [ "multi-user.target" ];

      environment = {
        RUST_LOG = lib.mkDefault "mediarr=info,topcoat=info,sqlx=warn";
      };

      serviceConfig = {
        Type = "simple";
        User = cfg.user;
        Group = cfg.group;
        WorkingDirectory = cfg.dataDir;
        StateDirectory = lib.mkIf (cfg.dataDir == "/var/lib/mediarr") "mediarr";
        StateDirectoryMode = "0750";
        RuntimeDirectory = "mediarr";
        RuntimeDirectoryMode = "0750";
        UMask = "0027";
        ExecStartPre = "${lib.getExe cfg.package} --check-config --config ${lib.escapeShellArg (toString effectiveConfigFile)}";
        ExecStart = "${lib.getExe cfg.package} --config ${lib.escapeShellArg (toString effectiveConfigFile)}";
        Restart = "on-failure";
        RestartSec = "5s";
        TimeoutStopSec = "30s";

        # Sandboxing
        NoNewPrivileges = true;
        PrivateTmp = true;
        PrivateDevices = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectControlGroups = true;
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
        ];
        RestrictNamespaces = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        ReadWritePaths = [ cfg.dataDir ] ++ map (p: "-${p}") (mediaPaths ++ cfg.readWritePaths);
      }
      // lib.optionalAttrs (cfg.environmentFile != null) {
        EnvironmentFile = cfg.environmentFile;
      };
    };
  };
}
