{ ... }:
{
  perSystem =
    {
      config,
      pkgs,
      mediarrNix,
      ...
    }:
    let
      pkg = config.packages.mediarr-static;
      version = mediarrNix.cargoToml.package.version;

      appLayout = pkgs.runCommand "mediarr-container-layout" { } ''
        mkdir -p "$out/app" "$out/etc"
        ln -s "${pkg}/bin/mediarr" "$out/app/mediarr"
        ln -s "${pkg}/share/mediarr/assets" "$out/app/assets"

        cat > "$out/etc/passwd" <<EOF
        root:x:0:0:root:/root:/sbin/nologin
        nonroot:x:65532:65532:nonroot:/:/sbin/nologin
        EOF

        cat > "$out/etc/group" <<EOF
        root:x:0:
        nonroot:x:65532:
        EOF
      '';
    in
    {
      packages.docker-image = pkgs.dockerTools.buildLayeredImage {
        name = "ghcr.io/boscovn/mediarr";
        tag = "v${version}";

        contents = [
          pkgs.cacert
          pkgs.tzdata
          appLayout
        ];

        enableFakechroot = true;
        fakeRootCommands = ''
          mkdir -p ./config ./data ./tmp
          chown 65532:65532 ./config ./data
          chmod 0755 ./config ./data
          chmod 1777 ./tmp
        '';

        config = {
          User = "65532:65532";
          WorkingDir = "/";
          Entrypoint = [ "/app/mediarr" ];
          Env = [
            "MEDIARR_CONFIG=/config/config.toml"
            "MEDIARR_DATA_DIR=/data"
            "MEDIARR_ASSETS_DIR=/app/assets"
            "RUST_LOG=mediarr=info,topcoat=info,sqlx=warn"
            "SSL_CERT_FILE=/etc/ssl/certs/ca-bundle.crt"
          ];
          ExposedPorts = {
            "3000/tcp" = { };
          };
          Volumes = {
            "/config" = { };
            "/data" = { };
          };
          Healthcheck = {
            Test = [
              "CMD"
              "/app/mediarr"
              "healthcheck"
            ];
            Interval = 30000000000;
            Timeout = 5000000000;
            StartPeriod = 10000000000;
            Retries = 3;
          };
          Labels = {
            "org.opencontainers.image.title" = "Mediarr";
            "org.opencontainers.image.description" = mediarrNix.cargoToml.package.description;
            "org.opencontainers.image.source" = "https://github.com/boscovn/mediarr";
            "org.opencontainers.image.licenses" = "MIT";
            "org.opencontainers.image.version" = version;
          };
        };
      };
    };
}
