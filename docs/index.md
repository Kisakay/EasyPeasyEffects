# EasyPeasyEffects

**Microphone effects for PipeWire that never touch your other streams.**

EasyPeasyEffects cleans up your voice (noise suppression, noise gate,
equalizer, compressor, auto gain, pitch, limiter) and hands the result to
your applications as a **virtual microphone**. Pick it in Discord, OBS or
your browser, and that's it.

![The EasyPeasyEffects window](assets/screenshots/window.png)

## Why another one?

[EasyEffects](https://github.com/wwmm/easyeffects) is great, but it applies
its effects by grabbing your applications' streams: install it to clean your
mic, and it may also start processing your music, your games and your calls.
EasyPeasyEffects does **one** thing:

- it reads **only** the microphone you pick (or the system default);
- it writes **only** to its own virtual microphone, plus an optional output
  you choose (for example a [VeeMeeter](https://github.com/Kisakay/VeeMeeter)
  strip);
- it never moves, captures or retargets any other stream.

## Highlights

- **Noise suppression built in**: RNNoise rewritten in Rust (nnnoiseless), no
  LADSPA plugin to install.
- **Seven effects, any order**: up to 16 effects in the chain, each one with
  live activity (voice probability, gain reduction).
- **Presets**: *Clean voice*, *Broadcast*, *Light*, *Flat*, and your own.
- **A small daemon** that keeps the virtual microphone alive when the window
  is closed, driven by the window or by [`easypeasyeffects ctl`](cli.md).
- **Native**: one Rust binary (engine, window, CLI); the window uses
  libcosmic, the COSMIC toolkit, and follows the system theme.
- **NixOS ready**: flake, NixOS and home-manager modules.

[Install it](installation.md){ .md-button .md-button--primary }
[Tour of the window](gui.md){ .md-button }
