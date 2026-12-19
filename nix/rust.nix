{ inputs, ... }:
{
  perSystem =
    {
      pkgs,
      lib,
      system,
      ...
    }:
    let
      rustPkgs = import inputs.nixpkgs {
        inherit system;
        overlays = [ inputs.rust-overlay.overlays.default ];
      };

      muslTarget = pkgs.pkgsStatic.stdenv.hostPlatform.rust.rustcTarget;
      muslTargetUnderscore = builtins.replaceStrings [ "-" ] [ "_" ] muslTarget;
      muslTargetUpper = lib.toUpper muslTargetUnderscore;

      rustToolchain = rustPkgs.rust-bin.fromRustupToolchainFile ../rust-toolchain.toml;
      rustToolchainStatic = rustToolchain.override {
        targets = [ muslTarget ];
      };

      craneLib = (inputs.crane.mkLib pkgs).overrideToolchain (_: rustToolchain);
      craneLibStatic = (inputs.crane.mkLib pkgs).overrideToolchain (_: rustToolchainStatic);

      iconifyCache = pkgs.runCommand "mediarr-iconify-cache" { } ''
        mkdir -p "$out"
        ln -s ${inputs.iconify-lucide} "$out/lucide.json"
      '';

      cargoToml = builtins.fromTOML (builtins.readFile ../Cargo.toml);
      version = cargoToml.workspace.package.version;

      src = lib.fileset.toSource {
        root = ../.;
        fileset = lib.fileset.unions [
          ../Cargo.toml
          ../Cargo.lock
          ../build.rs
          ../styles.css
          ../src
          ../migrations
          ../l10n
          ../tests
          ../tools
          ../config.example.toml
          ../deny.toml
        ];
      };

      commonArgs = {
        inherit src version;
        pname = cargoToml.package.name;
        strictDeps = true;

        nativeBuildInputs = [
          pkgs.pkg-config
          pkgs.tailwindcss_4
        ];

        TAILWIND_CLI = lib.getExe pkgs.tailwindcss_4;
        ICONIFY_CACHE_DIR = "${iconifyCache}";
      };

      cargoArtifacts = craneLib.buildDepsOnly (
        commonArgs
        // {
          pname = "${cargoToml.package.name}-deps";
        }
      );

      staticCc = "${pkgs.pkgsStatic.stdenv.cc}/bin/${pkgs.pkgsStatic.stdenv.cc.targetPrefix}cc";
      staticAr = "${pkgs.pkgsStatic.stdenv.cc.bintools}/bin/${pkgs.pkgsStatic.stdenv.cc.bintools.targetPrefix}ar";

      commonStaticArgs = commonArgs // {
        nativeBuildInputs = commonArgs.nativeBuildInputs ++ [
          pkgs.pkgsStatic.stdenv.cc
        ];

        CARGO_BUILD_TARGET = muslTarget;
        "CC_${muslTargetUnderscore}" = staticCc;
        "AR_${muslTargetUnderscore}" = staticAr;
        "CARGO_TARGET_${muslTargetUpper}_LINKER" = staticCc;
        "CARGO_TARGET_${muslTargetUpper}_RUSTFLAGS" = "-C target-feature=+crt-static";

        doCheck = false;
      };

      cargoArtifactsStatic = craneLibStatic.buildDepsOnly (
        commonStaticArgs
        // {
          pname = "${cargoToml.package.name}-static-deps";
        }
      );

      mkMediarr =
        {
          crane,
          artifacts,
          args,
        }:
        crane.buildPackage (
          args
          // {
            cargoArtifacts = artifacts;
            cargoExtraArgs = "-p mediarr -p bundle-assets";
            doCheck = false;

            postInstall = ''
              mkdir -p "$out/share/mediarr/assets" "$out/share/doc/mediarr"
              "$out/bin/bundle-assets" "$out/bin/mediarr" "$out/share/mediarr/assets"
              rm -f "$out/bin/bundle-assets"
              install -Dm644 config.example.toml "$out/share/doc/mediarr/config.example.toml"
            '';

            meta = {
              description = cargoToml.package.description;
              homepage = cargoToml.package.homepage;
              license = lib.licenses.mit;
              mainProgram = "mediarr";
              platforms = lib.platforms.linux;
            };
          }
        );
    in
    {
      _module.args.mediarrNix = {
        inherit
          cargoToml
          version
          iconifyCache
          rustToolchain
          rustToolchainStatic
          muslTarget
          craneLib
          craneLibStatic
          src
          commonArgs
          cargoArtifacts
          commonStaticArgs
          cargoArtifactsStatic
          mkMediarr
          ;
      };
    };
}
