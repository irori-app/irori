{
  lib,
  irori-unwrapped,
  steam,
  extraEnv ? { },
  extraLibraries ? _: [ ],
  extraPkgs ? _: [ ],
  extraProfile ? "",
}:

steam.buildRuntimeEnv {
  pname = "irori";
  inherit (irori-unwrapped) version;
  inherit extraProfile;

  # FUSE can't mount inside bwrap
  extraEnv = {
    APPIMAGE_EXTRACT_AND_RUN = "1";
  }
  // extraEnv;

  extraInstallCommands = ''
    mkdir -p $out/bin $out/share/wayland-sessions
    ln -s ${irori-unwrapped}/share/applications $out/share/applications
    ln -s ${irori-unwrapped}/share/icons $out/share/icons
    ln -s ${irori-unwrapped}/share/metainfo $out/share/metainfo
    printf '#!/bin/sh\nexport IRORI_BIN="%s/bin/irori"\nexec "%s/bin/irori-session" "$@"\n' "$out" "${irori-unwrapped}" > "$out/bin/irori-session"
    chmod 755 "$out/bin/irori-session"
    substitute ${irori-unwrapped}/share/wayland-sessions/irori-session.desktop \
      $out/share/wayland-sessions/irori-session.desktop \
      --replace-fail "TryExec=${irori-unwrapped}/bin/irori-session" "TryExec=$out/bin/irori-session" \
      --replace-fail "Exec=${irori-unwrapped}/bin/irori-session" "Exec=$out/bin/irori-session"
  '';

  # Libraries for Wine and native games run outside the Steam runtime, as in nixpkgs' lutris
  extraLibraries =
    pkgs:
    with pkgs;
    [
      alsa-lib
      cups
      dbus
      fontconfig
      freetype
      glib
      gnutls
      gst_all_1.gst-libav
      gst_all_1.gst-plugins-bad
      gst_all_1.gst-plugins-base
      gst_all_1.gst-plugins-good
      gst_all_1.gst-plugins-ugly
      gst_all_1.gstreamer
      krb5
      libpulseaudio
      libusb1
      libv4l
      libxcomposite
      libxcursor
      libxi
      libxinerama
      libxkbcommon
      libxrandr
      libxrender
      libxxf86vm
      ocl-icd
      sdl2-compat
    ]
    ++ extraLibraries pkgs;

  extraPkgs = pkgs: [ irori-unwrapped ] ++ extraPkgs pkgs;
  privateTmp = false;
  runScript = lib.getExe irori-unwrapped;

  passthru.providedSessions = [ "irori-session" ];

  meta = irori-unwrapped.meta // {
    platforms = [ "x86_64-linux" ];
  };
}
