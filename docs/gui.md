# The window

Run `easypeasyeffects` (or pick it in your application menu). If the engine
is not running yet, the window starts it, through the systemd user service
when it is installed. Launching it again brings the open window back instead
of opening a second one.

Closing the window does **not** stop the engine: your virtual microphone
stays clean. Use **Stop engine** in the header bar to stop it.

![The window](assets/screenshots/window.png)

## Devices

| Field | What it does |
|---|---|
| **Microphone** | The microphone to clean up. *System default* follows your desktop's default microphone (never EasyPeasyEffects itself). An unplugged device stays selected and comes back by itself. When VeeMeeter drives EasyPeasyEffects, it shows *Picked by VeeMeeter · …* and is set from VeeMeeter instead. |
| **Also play on** | An output that also receives the cleaned voice, for example a VeeMeeter strip or a recorder. *Nowhere* keeps it on the virtual microphone only. |
| **Virtual microphone** | The name applications show for the virtual microphone. Press Enter or leave the field to apply it. |

Under them, **IN** and **OUT** show the peak level before and after the
effects, each with its own gain (−24 … +24 dB). The status line shows the
processing latency, or what is missing (microphone not found, output not
available).

## Effects

Effects run **top to bottom**. Each card has:

- a **switch** to turn the effect on or off (without a click in the audio);
- a live **activity** meter: voice probability for noise suppression, gain
  reduction for the gate, compressor and limiter, gain for auto gain;
- a **•••** menu: move up, move down, reset to defaults, remove;
- one slider per setting. Drag it, or scroll over it with the mouse wheel.

The equalizer shows its **response curve** above its bands. Each band has a
type (low cut, low shelf, peak, high shelf, high cut), a frequency on a
logarithmic scale, a gain (except for cuts) and a Q. **+ Add band** adds one
(up to 16), **✕** removes it.

![Equalizer bands and the rest of the chain](assets/screenshots/equalizer.png)

See [Effects](effects.md) for what every setting does.

## Header bar

- **Presets** (shows the current preset): load a preset, delete one of yours,
  or save the current chain under a new name.
- **+ Add effect**: adds an effect at the end of the chain.
- **BYPASS**: skip every effect; the virtual microphone gets your raw voice.
- **About**: version and links.
- **Stop engine** and the PipeWire status on the right.

![Presets](assets/screenshots/presets.png)
