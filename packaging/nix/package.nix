{
  lib,
  stdenv,
  fetchurl,
  rustPlatform,
  pkg-config,
  makeWrapper,
  fontconfig,
  freetype,
  libGL,
  libX11,
  libxcb,
  libxkbcommon,
  vulkan-loader,
  wayland,
}:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "pled-harness";
  version = "1.2.0";

  # The source tarball is the workspace plus the pgpui GUI and rush-p shell forks it
  # needs, side by side: pled-harness/, pgpui/ and rush-p/, with the workspace's `../pgpui` and
  # `../rush-p` path dependencies resolving inside it.
  src = fetchurl {
    url = "https://github.com/tridtsatx/pled/releases/download/v${finalAttrs.version}/pled-harness-src-${finalAttrs.version}.tar.gz";
    # TODO: replace with `nix hash file` of the tarball (see packaging/README.md).
    hash = lib.fakeHash;
  };

  # Two top-level directories: unpack both, build in the workspace, keep ../pgpui and ../rush-p reachable.
  sourceRoot = "pled-harness";

  # TODO: fill from the hash in the first build's error message (see packaging/README.md).
  cargoHash = lib.fakeHash;

  cargoBuildFlags = [
    "--package"
    "pled-harness"
  ];

  # The tests open windows and talk to a daemon; the package is the binary.
  doCheck = false;

  nativeBuildInputs = [
    makeWrapper
    pkg-config
  ];

  buildInputs = [
    fontconfig
    freetype
    libGL
    libX11
    libxcb
    libxkbcommon
    vulkan-loader
    wayland
  ];

  postInstall = ''
    ln -s pled $out/bin/pled-harness

    install -Dm644 assets/pled-mark.svg $out/share/icons/hicolor/scalable/apps/pled.svg
    install -Dm644 ${./pled.desktop} $out/share/applications/pled.desktop
    install -Dm644 ${./pled-url-handler.desktop} $out/share/applications/pled-url-handler.desktop
  '';

  # The window libraries are dlopen'ed at run time, so they are not in the binary's NEEDED list.
  postFixup = ''
    wrapProgram $out/bin/pled \
      --suffix LD_LIBRARY_PATH : ${lib.makeLibraryPath [
        fontconfig
        freetype
        libGL
        libX11
        libxcb
        libxkbcommon
        vulkan-loader
        wayland
      ]}
  '';

  meta = {
    description = "Background-first TUI coding agent with a GPUI desktop GUI, a daemon, ACP and remote control";
    homepage = "https://pled.sh";
    license = lib.licenses.agpl3Plus;
    mainProgram = "pled";
    platforms = lib.platforms.linux;
  };
})
