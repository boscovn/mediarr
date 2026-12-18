{ ... }:
{
  perSystem =
    {
      pkgs,
      lib,
      mediarrNix,
      ...
    }:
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
            package = mediarrNix.rustToolchain;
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
