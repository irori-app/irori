{
  description = "Irori game launcher, built from this checkout";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      inherit (nixpkgs) lib;
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems =
        f:
        lib.genAttrs systems (
          system:
          let
            pkgs = nixpkgs.legacyPackages.${system};
            # The same Rust as CI and releases
            rust = (rust-overlay.lib.mkRustBin { } pkgs).fromRustupToolchainFile ./rust-toolchain.toml;
          in
          f {
            inherit pkgs rust;
            irori-unwrapped = pkgs.callPackage ./nix/irori-unwrapped.nix {
              rustPlatform = pkgs.makeRustPlatform {
                cargo = rust;
                rustc = rust;
              };
            };
          }
        );
    in
    {
      packages = forAllSystems (
        { pkgs, irori-unwrapped, ... }:
        let
          inherit (pkgs.stdenv.hostPlatform) isx86_64;
          irori = pkgs.callPackage ./nix/irori.nix { inherit irori-unwrapped; };
        in
        {
          inherit irori-unwrapped;
          default = if isx86_64 then irori else irori-unwrapped;
        }
        // lib.optionalAttrs isx86_64 { inherit irori; }
      );

      devShells = forAllSystems (
        {
          pkgs,
          rust,
          irori-unwrapped,
        }:
        {
          default = pkgs.mkShell {
            inputsFrom = [ irori-unwrapped ];
            packages = with pkgs; [
              (rust.override {
                extensions = [
                  "rust-analyzer"
                  "rust-src"
                ];
              })
              cargo-deny
              cargo-nextest
              perl
              procps
              python3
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
        }
      );
    };
}
