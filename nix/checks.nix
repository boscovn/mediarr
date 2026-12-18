{ ... }:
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
      scriptsSrc = lib.fileset.toSource {
        root = ../.;
        fileset = ../scripts;
      };
    in
    {
      checks = {
        mediarr = config.packages.mediarr;

        clippy = mediarrNix.craneLib.cargoClippy (
          mediarrNix.commonArgs
          // {
            cargoArtifacts = mediarrNix.cargoArtifacts;
            cargoClippyExtraArgs = "--workspace --all-targets -- --deny warnings";
          }
        );

        nextest = mediarrNix.craneLib.cargoNextest (
          mediarrNix.commonArgs
          // {
            cargoArtifacts = mediarrNix.cargoArtifacts;
            partitions = 1;
            partitionType = "count";
            nativeCheckInputs = [ pkgs.cacert ];
            preCheck = ''
              export SSL_CERT_FILE="${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt"
            '';
          }
        );

        deny-offline = mediarrNix.craneLib.cargoDeny {
          inherit (mediarrNix) src;
          cargoDenyChecks = "licenses bans sources";
        };

        docs = config.packages.docs;

        shellcheck =
          pkgs.runCommand "mediarr-shellcheck"
            {
              nativeBuildInputs = [ pkgs.shellcheck ];
            }
            ''
              shellcheck ${scriptsSrc}/scripts/*.sh
              touch "$out"
            '';
      };

      devShells.ci = pkgs.mkShellNoCC {
        packages = [
          pkgs.cargo-deny
          pkgs.mdbook
          pkgs.git
          pkgs.skopeo
          pkgs.regclient
          pkgs.jq
        ];
      };
    };
}
