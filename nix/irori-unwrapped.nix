{
  lib,
  stdenv,
  aria2,
  aurelia,
  bubblewrap,
  cabextract,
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
  pkg-config,
  pulseaudio,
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
  withWebLogin ? true, # If false, Xbox login does not work
}:

let
  root = ../.;
  cargoToml = lib.importTOML (root + "/Cargo.toml");
in
rustPlatform.buildRustPackage {
  pname = "irori-unwrapped";
  inherit (cargoToml.workspace.package) version;

  __structuredAttrs = true;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      (root + "/Cargo.toml")
      (root + "/Cargo.lock")
      (root + "/assets")
      (root + "/crates")
      (root + "/packaging")
      (root + "/.github/workflows/release.yml")
    ];
  };

  nativeBuildInputs = [
    llvmPackages.bintools
    makeBinaryWrapper
    pkg-config
  ]
  ++ lib.optionals withWebLogin [ wrapGAppsHook3 ];

  # nixpkgs-unstable ships glibc >= 2.39 (DT_RELR safe); use Nix-wrapped lld
  # with --icf=safe, pack-relative-relocs, and force-unwind-tables=no (stripped
  # panic=abort release) to shrink .text, .eh_frame, and .rela.dyn.
  RUSTFLAGS = "-C link-arg=-fuse-ld=lld -C link-arg=-Wl,--icf=safe -C link-arg=-Wl,-z,pack-relative-relocs -C force-unwind-tables=no";

  buildInputs = [
    fontconfig
    freetype
    libxcb
    libxkbcommon
    sqlite
    udev
    zstd
  ]
  ++ lib.optionals withWebLogin [
    glib-networking
    gtk3
    webkitgtk_4_1
  ];

  cargoLock.lockFile = root + "/Cargo.lock";

  postInstall = ''
    install -Dm644 packaging/irori.desktop -t $out/share/applications
    install -Dm644 packaging/session/irori-session.desktop -t $out/share/wayland-sessions
    substituteInPlace $out/share/wayland-sessions/irori-session.desktop \
      --replace-fail "TryExec=irori-session" "TryExec=$out/bin/irori-session" \
      --replace-fail "Exec=irori-session" "Exec=$out/bin/irori-session"
    install -Dm644 packaging/irori.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 packaging/irori-symbolic.svg -t $out/share/icons/hicolor/symbolic/apps
    install -Dm644 packaging/linux/app.irori.Irori.metainfo.xml -t $out/share/metainfo
  '';

  # Upstream CI runs the test suite; `nix develop` has what it needs
  doCheck = false;
  doInstallCheck = true;
  nativeInstallCheckInputs = [ versionCheckHook ];

  postFixup = ''
    patchelf --add-rpath ${
      lib.makeLibraryPath [
        libGL
        vulkan-loader
        wayland
      ]
    } $out/bin/irori
    wrapProgram $out/bin/irori \
      --prefix PATH : ${
        lib.makeBinPath (
          [
            aria2 # BitTorrent downloads
            aurelia # Steam installs and Workshop, opt-in
            bubblewrap # per-game sandbox
            cabextract # winetricks
            curl # winetricks
            desktop-file-utils # shortcuts
            ffmpeg # videos
            fuse-overlayfs # mod overlays
            grim # screenshots
            innoextract # GOG Windows offline installers
            libarchive # .rar mods
            ludusavi # save backups
            p7zip # winetricks
            pciutils # system info
            pulseaudio # volume controls (pactl)
          ]
          ++ lib.optionals stdenv.hostPlatform.isx86_64 [
            umu-launcher # Proton games
          ]
          ++ [
            unzip # GOG Linux offline installers, winetricks
            vulkan-tools # system info
            xdg-utils # opening links, irori:// and nxm:// handlers
            yt-dlp # trailers
            zenity # winetricks
          ]
        )
      }
    wrapProgram $out/bin/irori-session \
      --set-default IRORI_BIN $out/bin/irori
    ${lib.optionalString withWebLogin "wrapGApp $out/bin/irori-sign-in"}
  '';

  cargoBuildFlags = [
    "--package=irori"
    "--package=irori-session"
  ]
  ++ lib.optionals withWebLogin [ "--package=irori-sign-in" ];

  dontWrapGApps = true;

  passthru.providedSessions = [ "irori-session" ];

  meta = {
    description = "Native game launcher for Epic, GOG, Amazon, itch.io, Steam and emulators";
    homepage = "https://irori.app";
    license = lib.licenses.gpl3Plus;
    platforms = lib.platforms.linux;
    mainProgram = "irori";
  };
}
