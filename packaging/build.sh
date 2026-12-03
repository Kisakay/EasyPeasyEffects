#!/usr/bin/env bash
# Construit, teste et empaquette EasyPeasyEffects DANS un conteneur de distribution.
#   usage : packaging/build.sh <debian|ubuntu|fedora|arch>   (depuis la racine)
# Utilisé par la CI (.github/workflows/ci.yml) et en local :
#   podman run --rm --cpus 4 -v "$PWD":/src:Z -w /src debian:trixie packaging/build.sh debian
# Les paquets atterrissent dans dist/.
set -euo pipefail
family=${1:?usage: packaging/build.sh <debian|ubuntu|fedora|arch>}
jobs=${CARGO_BUILD_JOBS:-4}
export CARGO_BUILD_JOBS=$jobs CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-target/$family}

case $family in
  debian|ubuntu)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends \
      ca-certificates curl git build-essential pkg-config clang libclang-dev libpipewire-0.3-dev \
      libxkbcommon-dev libwayland-dev libfontconfig-dev libfreetype-dev libexpat1-dev >/dev/null
    ;;
  fedora)
    dnf install -y -q gcc clang clang-devel pkgconf-pkg-config pipewire-devel curl git \
      libxkbcommon-devel wayland-devel fontconfig-devel freetype-devel expat-devel >/dev/null
    ;;
  arch)
    pacman -Syu --noconfirm --needed base-devel clang pipewire curl git libxkbcommon wayland fontconfig freetype2 expat vulkan-icd-loader >/dev/null
    ;;
  *) echo "unknown family $family" >&2; exit 2 ;;
esac

# Rust stable via rustup (les rustc des distros LTS sont trop anciens pour l'édition 2024).
if ! command -v cargo >/dev/null; then
  curl -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal --component clippy
  # shellcheck disable=SC1091
  . "$HOME/.cargo/env"
fi

cargo build --release --locked
cargo test --release --locked
mkdir -p dist
# Sans tiret : interdit dans une release RPM, ambigu dans une révision Debian.
# shellcheck disable=SC1091
id=$( . /etc/os-release && echo "${ID}${VERSION_ID:-}" )
version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)

# Archive à extraire dans / (binaire, .desktop, icône, service, doc, licence).
tarball() { # tarball <nom du fichier>
  root=dist/root
  rm -rf "$root"
  install -Dm755 "$CARGO_TARGET_DIR/release/easypeasyeffects" "$root/usr/bin/easypeasyeffects"
  install -Dm644 assets/easypeasyeffects.desktop "$root/usr/share/applications/easypeasyeffects.desktop"
  install -Dm644 assets/easypeasyeffects.svg "$root/usr/share/icons/hicolor/scalable/apps/easypeasyeffects.svg"
  install -Dm644 assets/easypeasyeffects.service "$root/usr/lib/systemd/user/easypeasyeffects.service"
  install -Dm644 README.md "$root/usr/share/doc/easypeasyeffects/README.md"
  install -Dm644 LICENSE "$root/usr/share/licenses/easypeasyeffects/LICENSE"
  tar -C "$root" --owner=0 --group=0 -czf "dist/$1" usr
  rm -rf "$root"
}

case $family in
  debian|ubuntu)
    cargo install --locked -q cargo-deb
    # cargo-deb trouve le binaire via CARGO_TARGET_DIR (exporté plus haut).
    cargo deb --no-build --no-strip -o "dist/" --deb-revision "1~$id"
    # Archive Linux générique, construite sur Debian (glibc ancienne, donc
    # compatible avec les distributions plus récentes) : c'est elle que le
    # paquet Nix `easypeasyeffects-bin` télécharge, sans rien compiler.
    case $id in debian*) tarball "easypeasyeffects-$version-linux-x86_64.tar.gz" ;; esac
    ;;
  fedora)
    cargo install --locked -q cargo-generate-rpm
    cargo generate-rpm --target-dir "$CARGO_TARGET_DIR" -o "dist/" -s "release = '1.$id'"
    ;;
  arch)
    # `sudo tar -xzf easypeasyeffects-*-arch-x86_64.tar.gz -C /`.
    tarball "easypeasyeffects-$version-arch-x86_64.tar.gz"
    ;;
esac
ls -la dist/
