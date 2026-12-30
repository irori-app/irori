{
  lib,
  stdenv,
  aria2,
  aurelia,
  bubblewrap,
  cabextract,
  cacert,
  curl,
  desktop-file-utils,
  ffmpeg,
  fontconfig,
  freetype,
  fuse-overlayfs,
  glib-networking,
  grim,
  gtk3,
  innoextract,
  libGL,
  libarchive,
  libxcb,
  libxkbcommon,
  llvmPackages,
  ludusavi,
  makeBinaryWrapper,
  p7zip,
  pciutils,
  perl,
  pkg-config,
  procps,
  pulseaudio,
  python3,
  rustPlatform,
  sqlite,
  udev,
  umu-launcher,
  unzip,
  versionCheckHook,
  vulkan-loader,
  vulkan-tools,
  wayland,
  webkitgtk_4_1,
  wrapGAppsHook3,
  xdg-utils,
  yt-dlp,
  zenity,
  zstd,
  withWebLogin ? true, # Linux only: if false, Xbox login does not work
  bnetGamelogin ? null, # Optional prebuilt irori-bnet-gamelogin.exe Windows helper
  includeReleaseWorkflow ? false, # Only flake checks need release.yml for app-update tests
}:

let
  inherit (stdenv.hostPlatform) isDarwin isLinux isx86_64;
  root = ../.;
  cargoToml = lib.importTOML (root + "/Cargo.toml");
  inherit (cargoToml.workspace.package) version;
  binDir = if isDarwin then "$out/Applications/Irori.app/Contents/MacOS" else "$out/bin";
in
rustPlatform.buildRustPackage {
  pname = "irori-unwrapped";
  inherit version;

  __structuredAttrs = true;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions (
      [
        (root + "/Cargo.toml")
        (root + "/Cargo.lock")
        (root + "/assets")
        (root + "/crates")
        (root + "/examples")
        (root + "/packaging")
        (root + "/tests/compat_corpus")
      ]
      ++ lib.optionals includeReleaseWorkflow [ (root + "/.github/workflows/release.yml") ]
    );
  };

  nativeBuildInputs = [
    makeBinaryWrapper
    pkg-config
  ]
  ++ lib.optionals isLinux [ llvmPackages.bintools ]
  ++ lib.optionals isDarwin [ python3 ]
  ++ lib.optionals (withWebLogin && isLinux) [ wrapGAppsHook3 ];

  # nixpkgs-unstable ships glibc >= 2.39 (DT_RELR safe); use Nix-wrapped lld
  # with --icf=safe, pack-relative-relocs, force-unwind-tables=no, and
  # discard-eh-frame.ld (stripped panic=abort release) to shrink .text,
  # .eh_frame, and .rela.dyn. Flake checks clear RUSTFLAGS for panic=unwind tests.
  RUSTFLAGS = lib.optionalString isLinux "-C link-arg=-fuse-ld=lld -C link-arg=-Wl,--icf=safe -C link-arg=-Wl,-z,pack-relative-relocs -C force-unwind-tables=no -C link-arg=-Wl,-T,${
    root + "/packaging/linux/discard-eh-frame.ld"
  }";

  # Apple Silicon hosted runners have 7 GiB RAM where single-CGU fat LTO thrashes
  # swap (~94m); thin LTO with 16 CGUs matches the official Flatpak profile while
  # keeping opt-level = 3 hot-crate overrides, opt-level = "s", and strip = true.
  env = lib.optionalAttrs isDarwin {
    CARGO_PROFILE_RELEASE_LTO = "thin";
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16";
  };

  buildInputs = [
    sqlite
    zstd
  ]
  ++ lib.optionals isLinux [
    fontconfig
    freetype
    libxcb
    libxkbcommon
    udev
  ]
  ++ lib.optionals (withWebLogin && isLinux) [
    glib-networking
    gtk3
    webkitgtk_4_1
  ];

  cargoLock.lockFile = root + "/Cargo.lock";

  postInstall =
    lib.optionalString isLinux ''
      install -Dm644 packaging/app.irori.Irori.desktop -t $out/share/applications
      install -Dm644 packaging/session/irori-session.desktop -t $out/share/wayland-sessions
      substituteInPlace $out/share/wayland-sessions/irori-session.desktop \
        --replace-fail "TryExec=irori-session" "TryExec=$out/bin/irori-session" \
        --replace-fail "Exec=irori-session" "Exec=$out/bin/irori-session"
      install -Dm644 packaging/app.irori.Irori.svg -t $out/share/icons/hicolor/scalable/apps
      install -Dm644 packaging/app.irori.Irori-symbolic.svg -t $out/share/icons/hicolor/symbolic/apps
      install -Dm644 packaging/linux/app.irori.Irori.metainfo.xml -t $out/share/metainfo
    ''
    + lib.optionalString (isLinux && bnetGamelogin != null) ''
      install -Dm644 ${bnetGamelogin} $out/libexec/irori/irori-bnet-gamelogin.exe
    ''
    + lib.optionalString isDarwin ''
      app=$out/Applications/Irori.app
      mkdir -p $app/Contents/{MacOS,Resources}
      mv $out/bin/* $app/Contents/MacOS
      install -Dm644 packaging/irori.icns -t $app/Contents/Resources
      ${lib.optionalString (bnetGamelogin != null) ''
        install -Dm644 ${bnetGamelogin} $app/Contents/Resources/irori-bnet-gamelogin.exe
      ''}
      # The same Info.plist as the release disk images
      python3 -c '
      import plistlib, sys
      sys.path.insert(0, "packaging")
      from macos_plist import macos_info
      info = macos_info(sys.argv[1])
      info["CFBundleIconFile"] = "irori.icns"
      with open(sys.argv[2], "wb") as f:
          plistlib.dump(info, f)
      ' ${version} $app/Contents/Info.plist
      ln -s ../Applications/Irori.app/Contents/MacOS/irori $out/bin/irori
    '';

  # The flake's checks run the tests, so a plain build skips compiling them
  doCheck = false;
  useNextest = true;
  checkType = "ci";
  cargoTestFlags = [ "--workspace" ];
  nativeCheckInputs = [
    cacert
    perl
    procps
  ];
  doInstallCheck = true;
  nativeInstallCheckInputs = [ versionCheckHook ];

  postFixup =
    lib.optionalString isLinux ''
      patchelf --add-rpath ${
        lib.makeLibraryPath [
          libGL
          vulkan-loader
          wayland
        ]
      } $out/bin/irori
    ''
    + ''
      wrapProgram ${binDir}/irori \
        --prefix PATH : ${
          lib.makeBinPath (
            [
              aria2 # BitTorrent downloads
              aurelia # Steam installs and Workshop, opt-in
              cabextract # winetricks
              curl # winetricks
              ffmpeg # videos
              innoextract # GOG Windows offline installers
              libarchive # .rar mods
              ludusavi # save backups
              p7zip # winetricks
              unzip # GOG Linux offline installers, winetricks
              yt-dlp # trailers
            ]
            ++ lib.optionals isLinux [
              bubblewrap # per-game sandbox
              desktop-file-utils # shortcuts
              fuse-overlayfs # mod overlays
              grim # screenshots
              pciutils # system info
              pulseaudio # volume controls (pactl)
              vulkan-tools # system info
              xdg-utils # opening links, irori:// and nxm:// handlers
              zenity # winetricks
            ]
            ++ lib.optionals (isLinux && isx86_64) [
              umu-launcher # Proton games
            ]
          )
        }
    ''
    + lib.optionalString isLinux ''
      wrapProgram $out/bin/irori-session \
        --set-default IRORI_BIN $out/bin/irori
      ${lib.optionalString withWebLogin "wrapGApp $out/bin/irori-sign-in"}
    '';

  cargoBuildFlags = [
    "--package=irori"
    "--package=irori-ext-host"
  ]
  ++ lib.optionals isLinux [ "--package=irori-session" ]
  ++ lib.optionals (withWebLogin && isLinux) [ "--package=irori-sign-in" ];

  dontWrapGApps = true;

  passthru = lib.optionalAttrs isLinux { providedSessions = [ "irori-session" ]; };

  meta = {
    description = "Native game launcher for Epic, GOG, Amazon, itch.io, Steam and emulators";
    homepage = "https://irori.app";
    license = lib.licenses.gpl3Plus;
    platforms = lib.platforms.linux ++ lib.platforms.darwin;
    mainProgram = "irori";
  };
}
