{
  description = "Mediarr — Self-hosted media manager and request portal built with Rust and Tokio Topcoat";

  nixConfig = {
    extra-substituters = [
      "https://mediarr.cachix.org"
      "https://devenv.cachix.org"
      "https://pre-commit-hooks.cachix.org"
      "https://cache.manic.systems"
    ];
    extra-trusted-public-keys = [
      "mediarr.cachix.org-1:3rPq+TKsHDcHyyIw6VPfTIy1z6UQ+mgijw89PsSLyg4="
      "devenv.cachix.org-1:w1cLUi8dv3hnoSPGAuibQv+f9TZLr6cv/Hm9XgU50cw="
      "pre-commit-hooks.cachix.org-1:Pkk3Panw5AW24TOv6kz3PvLhlH8puAsJTBbOPmBo7Rc="
      "cache.manic.systems-1:s6OZanN8Us8vRi0jVivP3qlMn0cYHBjBALKrNe5nH8s="
    ];
  };

  inputs = {
    empty = {
      url = "file:///dev/null";
      flake = false;
    };
    nixpkgs.follows = "empty";
  };

  outputs =
    { self, ... }@args:
    let
      inputs = (import ./.tack) {
        overrides = args.tackOverrides or { };
        flakeInputs = args;
      };
    in
    inputs.flake-parts.lib.mkFlake
      {
        inputs = inputs // {
          inherit self;
        };
      }
      {
        imports = [ ./nix ];
      };
}
