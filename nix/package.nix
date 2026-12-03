{ lib
, rustPlatform
, pkg-config
, llvmPackages
, makeWrapper
, pipewire
, libxkbcommon
, wayland
, fontconfig
, freetype
, expat
, pkgs
}:

let
  runtimeLibs = import ./runtime-libs.nix pkgs;
in
rustPlatform.buildRustPackage {
  pname = "easypeasyeffects";
  version = (lib.importTOML ../Cargo.toml).package.version;

  src = lib.cleanSourceWith {
    src = ../.;
    filter = path: type:
      let base = baseNameOf path; in
      !(lib.elem base [ "target" "result" ".git" ]);
  };

  cargoLock = {
    lockFile = ../Cargo.lock;
    # libcosmic et ses dépendances viennent de git (épinglées dans Cargo.lock).
    allowBuiltinFetchGit = true;
  };

  nativeBuildInputs = [ pkg-config rustPlatform.bindgenHook makeWrapper ];
  # libcosmic (fenêtre) : clavier et protocole Wayland, polices.
  buildInputs = [ pipewire libxkbcommon wayland fontconfig freetype expat ];

  postInstall = ''
    install -Dm644 assets/easypeasyeffects.desktop $out/share/applications/easypeasyeffects.desktop
    install -Dm644 assets/easypeasyeffects.svg $out/share/icons/hicolor/scalable/apps/easypeasyeffects.svg
    install -Dm644 assets/easypeasyeffects.service $out/lib/systemd/user/easypeasyeffects.service
    substituteInPlace $out/lib/systemd/user/easypeasyeffects.service \
      --replace-fail "/usr/bin/easypeasyeffects" "$out/bin/easypeasyeffects"
  '';

  postFixup = ''
    wrapProgram $out/bin/easypeasyeffects \
      --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath runtimeLibs}
  '';

  meta = {
    description = "Microphone effects for PipeWire (noise suppression, gate, EQ, compressor) that never touch your other streams";
    homepage = "https://github.com/Kisakay/EasyPeasyEffects";
    license = lib.licenses.gpl3Only;
    platforms = lib.platforms.linux;
    mainProgram = "easypeasyeffects";
  };
}
