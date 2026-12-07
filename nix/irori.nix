{
  lib,
  irori-unwrapped,
  steam,
}:

steam.buildRuntimeEnv {
  pname = "irori";
  inherit (irori-unwrapped) version;

  # FUSE can't mount inside bwrap
  extraEnv.APPIMAGE_EXTRACT_AND_RUN = "1";

  extraInstallCommands = ''
    ln -s ${irori-unwrapped}/share $out/share
  '';

  # Libraries for Wine and native games run outside the Steam runtime, as in nixpkgs' lutris
  extraLibraries =
    pkgs: with pkgs; [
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
    ];

  extraPkgs = _: [ irori-unwrapped ];
  privateTmp = false;
  runScript = lib.getExe irori-unwrapped;

  meta = irori-unwrapped.meta // {
    platforms = [ "x86_64-linux" ];
  };
}
