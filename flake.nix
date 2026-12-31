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
        "aarch64-darwin"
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
              # The Linux packages ship the Windows helper for Battle.net auto-login
              bnetGamelogin =
                if pkgs.stdenv.hostPlatform.isLinux then
                  lib.getExe (pkgs.pkgsCross.mingw-ucrt-x86_64-llvm.callPackage ./nix/bnet-gamelogin.nix { })
                else
                  null;
            };
          }
        );
    in
    {
      formatter = forAllSystems ({ pkgs, ... }: pkgs.nixfmt-tree);

      packages = forAllSystems (
        { pkgs, irori-unwrapped, ... }:
        let
          inherit (pkgs.stdenv.hostPlatform) isLinux isx86_64;
          withSteamRuntime = isLinux && isx86_64;
          irori = pkgs.callPackage ./nix/irori.nix { inherit irori-unwrapped; };
        in
        {
          inherit irori-unwrapped;
          default = if withSteamRuntime then irori else irori-unwrapped;
        }
        // lib.optionalAttrs withSteamRuntime { inherit irori; }
      );

      checks = forAllSystems (
        { pkgs, irori-unwrapped, ... }:
        let
          withRelease = irori-unwrapped.override { includeReleaseWorkflow = true; };
        in
        lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
          # Tests only: packages.irori-unwrapped is the release build. Clear
          # release RUSTFLAGS so panic=unwind test binaries keep `.eh_frame`,
          # and include release.yml only for `irori-app-update` unit tests.
          irori-unwrapped = withRelease.overrideAttrs (old: {
            pname = "irori-unwrapped-tests";
            env = (old.env or { }) // {
              RUSTFLAGS = "";
            };
            doCheck = true;
            dontCargoBuild = true;
            installPhase = "touch $out";
            dontFixup = true;
            doInstallCheck = false;
          });
        }
      );

      devShells = forAllSystems (
        {
          pkgs,
          rust,
          irori-unwrapped,
        }:
        let
          inherit (pkgs.stdenv.hostPlatform) isLinux;
          devRust = rust.override (old: {
            extensions = (old.extensions or [ ]) ++ [
              "rust-analyzer"
              "rust-src"
            ];
          });
        in
        {
          default = pkgs.mkShell (
            {
              inherit (irori-unwrapped) buildInputs;
              packages =
                with pkgs;
                [
                  devRust
                  cargo-deny
                  cargo-machete
                  cargo-nextest
                  perl
                  pkg-config
                  procps
                  python3
                ]
                ++ lib.optionals isLinux [ xvfb-run ];
            }
            // lib.optionalAttrs isLinux {
              # GPUI loads these at runtime
              LD_LIBRARY_PATH = lib.makeLibraryPath (
                with pkgs;
                [
                  libGL
                  vulkan-loader
                  wayland
                ]
              );
            }
          );
        }
      );
    };
}
