# Changelog

All notable changes to EasyPeasyEffects. Versions follow [SemVer](https://semver.org/).

## [0.1.0] - 2026-12-03

### Added

- **Effect chain in pure Rust**: noise suppression (RNNoise, through
  nnnoiseless: nothing to install), noise gate, parametric equalizer (up to
  16 bands), compressor, auto gain, pitch and lookahead limiter. Up to 16
  effects in any order, each one on/off without a click.
- **Built-in presets** *Clean voice*, *Broadcast*, *Light* and *Flat*, plus
  your own presets (effects and gains, never the devices).
- **A daemon that only touches your microphone**: it reads the microphone
  you pick (or the system default) and exposes the cleaned voice as a
  virtual microphone. It never moves, captures or retargets any other
  application stream. Optionally, it also plays the cleaned voice on an
  output you choose (for example a VeeMeeter strip).
- **Window built with libcosmic** (the COSMIC toolkit): microphone, extra
  output and virtual microphone name, input/output gains with peak meters,
  every effect as a card with live activity (voice probability, gain
  reduction), sliders with mouse-wheel support, and the equalizer response
  curve. Presets, bypass and engine stop in the header bar.
- **`easypeasyeffects ctl`** to drive everything from a terminal or a script.
- **VeeMeeter integration**: a `manage` socket command lets VeeMeeter pick the
  microphone while it is connected; the window shows *Picked by VeeMeeter ·
  …* and locks its microphone picker until VeeMeeter lets go.
- **Nix flake** with package, overlay, NixOS module and home-manager module,
  a hardened systemd user service, and `.deb` / `.rpm` / Arch packages built
  by CI.

[0.1.0]: https://github.com/Kisakay/EasyPeasyEffects/releases/tag/v0.1.0
