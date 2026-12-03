# Configuration

The engine is the only writer of its files:

| File | Content |
|---|---|
| `$XDG_CONFIG_HOME/easypeasyeffects/config.toml` | Devices, name, bypass, gains and the effect chain. |
| `$XDG_CONFIG_HOME/easypeasyeffects/presets/<name>.toml` | Your presets (chain and gains). |

(`$XDG_CONFIG_HOME` defaults to `~/.config`.) Every change made from the
window or `ctl` is saved right away, atomically. You can edit the file by
hand while the engine is stopped: out-of-range values are clamped and
duplicate ids renamed when it starts.

```toml
name = "Microphone (EasyPeasyEffects)"
# input = "alsa_input.usb-…"   # absent: the system default microphone
# target = "veemeeter.vi3"     # absent: virtual microphone only
bypass = false
input_gain_db = 0.0
output_gain_db = 0.0
preset = "Clean voice"

[[effect]]
id = "denoise1"
enabled = true
type = "denoise"
mix = 1.0
vad_threshold = 0.0

[[effect]]
id = "eq1"
enabled = true
type = "equalizer"

[[effect.bands]]
kind = "low_cut"
freq = 80.0
gain_db = 0.0
q = 0.71

[[effect]]
id = "limiter1"
enabled = true
type = "limiter"
ceiling_db = -1.0
release_ms = 60.0
```

`easypeasyeffects daemon --config <file>` uses another file.

## PipeWire nodes

| Node | Role |
|---|---|
| `easypeasyeffects.mic` | The virtual microphone (`Audio/Source`) applications record from. |
| `EasyPeasyEffects (input)` | The engine's capture stream, linked by the engine to your microphone only (`node.autoconnect = false`). |

Nothing else is created, and nothing else is moved.
