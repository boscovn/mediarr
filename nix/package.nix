{
  lib,
  rustPlatform,
  runCommand,
  pkg-config,
  tailwindcss_4,
  aws-lc,
  sqlite,
  cacert,
  iconifyLucide,
}:

let
  cargoToml = builtins.fromTOML (builtins.readFile ../Cargo.toml);
  iconifyCache = runCommand "mediarr-iconify-cache" { } ''
    mkdir -p "$out"
    ln -s ${iconifyLucide} "$out/lucide.json"
  '';
in
rustPlatform.buildRustPackage {
  pname = cargoToml.package.name;
  version = cargoToml.package.version;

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
    ];
  };

  cargoLock = {
    lockFile = ../Cargo.lock;
  };

  nativeBuildInputs = [
    pkg-config
    tailwindcss_4
  ];

  buildInputs = [
    aws-lc
    sqlite
  ];

  TAILWIND_CLI = "${tailwindcss_4}/bin/tailwindcss";
  ICONIFY_CACHE_DIR = "${iconifyCache}";

  cargoBuildFlags = [
    "-p"
    "mediarr"
    "-p"
    "bundle-assets"
  ];

  # Run unit & integration tests during checkPhase
  doCheck = true;

  nativeCheckInputs = [ cacert ];

  preCheck = ''
    export SSL_CERT_FILE="${cacert}/etc/ssl/certs/ca-bundle.crt"
  '';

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
