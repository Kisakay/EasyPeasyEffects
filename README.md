<div align="center">
  <img src="assets/easypeasyeffects.svg" alt="" width="96">
  <h1>EasyPeasyEffects</h1>
  <p><strong>Microphone effects for PipeWire that never touch your other streams.</strong></p>
  <p>Rust · PipeWire native · RNNoise built in · NixOS ready</p>
  <p>
    <a href="https://easy-peasy-effects.v.bzh/">Documentation</a> ·
    <a href="#install">Install</a> ·
    <a href="https://easy-peasy-effects.v.bzh/effects/">Effects</a> ·
    <a href="#command-line">CLI</a>
  </p>
</div>

EasyPeasyEffects cleans up your voice (noise suppression, noise gate,
equalizer, compressor, auto gain, pitch, limiter) and hands the result to
your applications as a **virtual microphone**. Pick it in Discord, OBS or
your browser, and that's it.

Unlike [EasyEffects](https://github.com/wwmm/easyeffects), it never grabs
your applications' streams: it **only** reads the microphone you pick and
**only** writes to its own virtual microphone (plus, if you want, an output
of your choice such as a [VeeMeeter](https://github.com/Kisakay/VeeMeeter)
strip). Your music, games and calls are left alone.

<p align="center">
  <img src="docs/assets/screenshots/window.png" alt="The EasyPeasyEffects window" width="100%">
</p>

## Features

- 🎙️ **One microphone in, one virtual microphone out**: nothing else in your
  PipeWire graph is moved, captured or retargeted.
- 🧹 **Noise suppression built in**: RNNoise rewritten in Rust
  ([nnnoiseless](https://github.com/jneem/nnnoiseless)), no plugin to install.
- 🎛️ **Seven effects, any order**: noise suppression, noise gate,
  parametric equalizer (up to 16 bands, with its response curve),
  compressor, auto gain, pitch and lookahead limiter. Up to 16 effects.
- 📊 **See what each effect does**: input/output peak meters and live
  activity per effect (voice probability, gain reduction, auto gain).
- 💾 **Presets**: *Clean voice*, *Broadcast*, *Light*, *Flat*, and your own.
- 🔇 **Bypass** in one click, and every effect switches on and off without a
  click in the audio.
- 🪶 **Native**: one Rust binary (engine, window and CLI). The window uses
  libcosmic, the COSMIC toolkit, and follows your system theme.
- 🧩 **Scriptable**: `easypeasyeffects ctl` and a JSON socket.
- ❄️ **NixOS ready**: flake with package, overlay, NixOS and home-manager
  modules, plus a hardened systemd user service.

## Install

### NixOS (flake)

```nix
{
  inputs.easypeasyeffects.url = "github:Kisakay/EasyPeasyEffects";

  outputs = { nixpkgs, easypeasyeffects, ... }: {
    nixosConfigurations.myhost = nixpkgs.lib.nixosSystem {
      modules = [
        easypeasyeffects.nixosModules.default
        { programs.easypeasyeffects.enable = true; }  # package + user service started with PipeWire
      ];
    };
  };
}
```

home-manager: import `easypeasyeffects.homeManagerModules.default` and set
`services.easypeasyeffects.enable = true;`.

### Debian, Ubuntu, Fedora, Arch

Grab the package for your distribution on the
[Releases page](https://github.com/Kisakay/EasyPeasyEffects/releases):

```sh
sudo apt install ./easypeasyeffects_*_amd64.deb            # Debian / Ubuntu
sudo dnf install ./easypeasyeffects-*.x86_64.rpm           # Fedora
sudo tar -xzf easypeasyeffects-*-arch-x86_64.tar.gz -C /   # Arch Linux
systemctl --user enable --now easypeasyeffects.service     # optional: start with every session
```

### Try it without installing

```sh
nix run github:Kisakay/EasyPeasyEffects
```

### From source

Rust ≥ 1.93, `clang`, `pkg-config` and the headers of `libpipewire-0.3`,
`xkbcommon`, `wayland`, `fontconfig`, `freetype` and `expat` (`nix develop`
provides them all):

```sh
git clone https://github.com/Kisakay/EasyPeasyEffects && cd EasyPeasyEffects
cargo build --release && ./target/release/easypeasyeffects
```

## 1-minute guide

1. Run `easypeasyeffects`. The engine starts and loads the *Clean voice*
   preset.
2. Under **Microphone**, keep *System default* or pick your microphone.
3. In Discord / OBS / your browser, choose **Microphone (EasyPeasyEffects)**
   as the input.
4. Talk, watch the meters, and tweak or add effects. Closing the window keeps
   the virtual microphone running; **Stop engine** stops it.

## With VeeMeeter

[VeeMeeter](https://github.com/Kisakay/VeeMeeter) drives EasyPeasyEffects
natively: tick **EasyPeasyEffects** in the FX panel of a microphone strip and
VeeMeeter starts it, hands it that microphone and mixes the cleaned voice.
Your EasyPeasyEffects window then shows *Picked by VeeMeeter*.

## Command line

```sh
easypeasyeffects ctl status                 # devices and the whole chain
easypeasyeffects ctl input "USB Microphone" # or: input default
easypeasyeffects ctl set comp1 ratio 4
easypeasyeffects ctl set eq1 b2.gain 3
easypeasyeffects ctl add gate --at 2
easypeasyeffects ctl preset load Broadcast
easypeasyeffects ctl bypass
```

See the [CLI reference](https://easy-peasy-effects.v.bzh/cli/).

## License

[GPL-3.0-only](LICENSE).
