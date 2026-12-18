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
      rustToolchain = rustPkgs.rust-bin.fromRustupToolchainFile ../rust-toolchain.toml;
    in
    {
      treefmt = {
        projectRootFile = "flake.nix";
        programs = {
          nixfmt.enable = true;
          taplo.enable = true;
          shfmt.enable = true;
          yamlfmt.enable = true;
          rustfmt = {
            enable = true;
            package = rustToolchain;
          };
        };
        settings = {
          global.excludes = [
            ".tack/default.nix"
            ".tack/pins.lock.json"
          ];
          formatter.rustfmt.priority = 1;
          formatter.topcoat = {
            command = lib.getExe pkgs.topcoat-cli;
            options = [ "fmt" ];
            includes = [ "*.rs" ];
            priority = 2;
          };
        };
      };
    };
}
