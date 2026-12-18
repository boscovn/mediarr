{ inputs, ... }:
{
  perSystem =
    { config, pkgs, ... }:
    {
      packages = {
        mediarr = pkgs.callPackage ./package.nix {
          iconifyLucide = inputs.iconify-lucide;
        };
        default = config.packages.mediarr;
      };

      checks.mediarr = config.packages.mediarr;
    };

  flake.overlays.default = final: _prev: {
    mediarr = final.callPackage ./package.nix {
      iconifyLucide = inputs.iconify-lucide;
    };
  };
}
