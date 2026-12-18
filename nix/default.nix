{ inputs, ... }:
{
  imports = [
    inputs.devenv.flakeModule
    inputs.treefmt-nix.flakeModule
    ./rust.nix
    ./packages.nix
    ./docker.nix
    ./checks.nix
    ./nixos.nix
    ./treefmt.nix
    ./devshell.nix
  ];

  systems = [
    "x86_64-linux"
    "aarch64-linux"
  ];

  perSystem =
    { system, ... }:
    {
      _module.args.pkgs = import inputs.nixpkgs {
        inherit system;
      };
    };
}
