{ self, ... }:
{
  perSystem =
    {
      config,
      pkgs,
      lib,
      mediarrNix,
      ...
    }:
    let
      version = mediarrNix.version;
      target = mediarrNix.muslTarget;

      docsSrc = lib.fileset.toSource {
        root = ../.;
        fileset = ../docs;
      };

      releaseExtras = lib.fileset.toSource {
        root = ../.;
        fileset = lib.fileset.unions [
          ../config.example.toml
          ../README.md
          ../LICENSE
          ../contrib
        ];
      };
    in
    {
      packages = {
        mediarr = mediarrNix.mkMediarr {
          crane = mediarrNix.craneLib;
          artifacts = mediarrNix.cargoArtifacts;
          args = mediarrNix.commonArgs;
        };

        mediarr-static = mediarrNix.mkMediarr {
          crane = mediarrNix.craneLibStatic;
          artifacts = mediarrNix.cargoArtifactsStatic;
          args = mediarrNix.commonStaticArgs;
        };

        release-tarball = pkgs.runCommand "mediarr-v${version}-${target}-tarball" { } ''
          STAGE="mediarr-v${version}-${target}"
          mkdir -p "$STAGE/assets" "$STAGE/contrib" "$out"

          cp "${config.packages.mediarr-static}/bin/mediarr" "$STAGE/mediarr"
          cp -r "${config.packages.mediarr-static}/share/mediarr/assets/." "$STAGE/assets/"
          cp "${releaseExtras}/config.example.toml" "${releaseExtras}/README.md" "${releaseExtras}/LICENSE" "$STAGE/"
          cp -r "${releaseExtras}/contrib/." "$STAGE/contrib/"

          chmod 0755 "$STAGE/mediarr"
          chmod -R a+rX,go-w "$STAGE/assets"

          ARCHIVE="$out/mediarr-v${version}-${target}.tar.gz"
          tar -czf "$ARCHIVE" "$STAGE"
          (cd "$out" && sha256sum "mediarr-v${version}-${target}.tar.gz" > "mediarr-v${version}-${target}.tar.gz.sha256")
        '';

        docs = pkgs.runCommand "mediarr-docs-${version}" { nativeBuildInputs = [ pkgs.mdbook ]; } ''
          mdbook build "${docsSrc}/docs" --dest-dir "$out"
        '';

        nixos-module-test = import ./nixos-test.nix { inherit self pkgs; };

        default = config.packages.mediarr;
      };
    };

  flake.overlays.default = final: _prev: {
    mediarr = self.packages.${final.stdenv.hostPlatform.system}.mediarr;
  };
}
