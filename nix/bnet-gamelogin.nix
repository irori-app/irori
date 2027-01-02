{
  lib,
  rustPlatform,
}:

let
  root = ../.;
  cargoToml = lib.importTOML (root + "/Cargo.toml");
in
rustPlatform.buildRustPackage {
  pname = "irori-bnet-gamelogin";
  inherit (cargoToml.workspace.package) version;

  __structuredAttrs = true;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      (root + "/Cargo.toml")
      (root + "/Cargo.lock")
      (root + "/crates")
    ];
  };

  cargoLock.lockFile = root + "/Cargo.lock";
  buildAndTestSubdir = "crates/bnet-gamelogin";

  # Link the runtime in, so the helper needs no libunwind.dll
  env.CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS = "-C target-feature=+crt-static";

  meta = {
    description = "Windows helper that hands a Battle.net login to a game";
    homepage = "https://irori.app";
    license = lib.licenses.gpl3Plus;
    platforms = lib.platforms.windows;
    mainProgram = "irori-bnet-gamelogin.exe";
  };
}
