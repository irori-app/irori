{
  description = "Irori game launcher, built from this checkout";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      inherit (nixpkgs) lib;
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (
        pkgs:
        let
          inherit (pkgs.stdenv.hostPlatform) isx86_64;
          irori-unwrapped = pkgs.callPackage ./nix/irori-unwrapped.nix { };
          irori = pkgs.callPackage ./nix/irori.nix { inherit irori-unwrapped; };
        in
        {
          inherit irori-unwrapped;
          default = if isx86_64 then irori else irori-unwrapped;
        }
        // lib.optionalAttrs isx86_64 { inherit irori; }
      );

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ (pkgs.callPackage ./nix/irori-unwrapped.nix { }) ];
          packages = with pkgs; [
            cargo-deny
            cargo-nextest
            clippy
            perl
            procps
            python3
            rust-analyzer
            rustfmt
            xvfb-run
          ];
          # GPUI loads these at runtime
          LD_LIBRARY_PATH = lib.makeLibraryPath (
            with pkgs;
            [
              libGL
              vulkan-loader
              wayland
            ]
          );
        };
      });
    };
}
