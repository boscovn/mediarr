{
  description = "Mediarr — Self-hosted media manager and request portal built with Rust and Tokio Topcoat";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs =
    { self, nixpkgs }:
    let
      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs supportedSystems (
          system:
          f {
            inherit system;
            pkgs = import nixpkgs { inherit system; };
          }
        );
    in
    {
      packages = forAllSystems (
        { pkgs, ... }:
        let
          mediarr = pkgs.callPackage ./nix/package.nix { };
        in
        {
          inherit mediarr;
          default = mediarr;
        }
      );

      overlays.default = final: _prev: {
        mediarr = final.callPackage ./nix/package.nix { };
      };

      nixosModules = {
        mediarr = import ./nix/nixos-module.nix self;
        default = self.nixosModules.mediarr;
      };

      checks = forAllSystems (
        { pkgs, system }:
        {
          mediarr = self.packages.${system}.mediarr;
        }
      );
    };
}
