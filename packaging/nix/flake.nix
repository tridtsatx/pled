{
  description = "Pled Harness packaging flake (upstream: https://github.com/tridtsatx/pled)";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
    in
    {
      packages.${system} = {
        pled-harness = pkgs.callPackage ./package.nix { };
        default = self.packages.${system}.pled-harness;
      };
    };
}
