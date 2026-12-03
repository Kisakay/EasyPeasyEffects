# Installation

EasyPeasyEffects needs **PipeWire** (with WirePlumber) on Linux.

## NixOS (flake)

```nix
# flake.nix
{
  inputs.easypeasyeffects.url = "github:Kisakay/EasyPeasyEffects";

  outputs = { nixpkgs, easypeasyeffects, ... }: {
    nixosConfigurations.myhost = nixpkgs.lib.nixosSystem {
      modules = [
        easypeasyeffects.nixosModules.default
        { programs.easypeasyeffects.enable = true; }
      ];
    };
  };
}
```

The module installs the package and a systemd **user** service started with
PipeWire, so the virtual microphone exists as soon as you log in. Set
`programs.easypeasyeffects.autostart = false;` to start it only when you open
the window.

Once a release is published, the module installs the binary built by CI
(`easypeasyeffects-bin`, only patched for NixOS): nothing is compiled on your
machine. `packages.<system>.easypeasyeffects` builds from source.

## home-manager

```nix
{
  imports = [ inputs.easypeasyeffects.homeManagerModules.default ];
  services.easypeasyeffects.enable = true;
}
```

## Debian, Ubuntu, Fedora, Arch

Download the package for your distribution from the
[Releases page](https://github.com/Kisakay/EasyPeasyEffects/releases) (every
file is listed in `SHA256SUMS`):

```sh
sudo apt install ./easypeasyeffects_*_amd64.deb            # Debian / Ubuntu
sudo dnf install ./easypeasyeffects-*.x86_64.rpm           # Fedora
sudo tar -xzf easypeasyeffects-*-arch-x86_64.tar.gz -C /   # Arch Linux
```

To start the engine with every session:

```sh
systemctl --user enable --now easypeasyeffects.service
```

Without the service, the window starts the engine itself when you open it.

## Try it without installing

```sh
nix run github:Kisakay/EasyPeasyEffects
```

## From source

You need Rust ≥ 1.93, `clang` (bindgen), `pkg-config` and the headers of
`libpipewire-0.3`, `xkbcommon`, `wayland`, `fontconfig`, `freetype` and
`expat`. With Nix, `nix develop` provides all of it; `packaging/build.sh`
lists the package names for each distribution.

```sh
git clone https://github.com/Kisakay/EasyPeasyEffects && cd EasyPeasyEffects
cargo build --release
./target/release/easypeasyeffects
```
