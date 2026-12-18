{ self, ... }:
{
  flake.nixosModules = {
    mediarr = import ./nixos-module.nix self;
    default = self.nixosModules.mediarr;
  };
}
