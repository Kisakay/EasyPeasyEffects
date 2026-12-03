# Troubleshooting & FAQ

### Applications don't list the virtual microphone

Check that the engine runs: the window's header shows *PipeWire x.y*, or run
`easypeasyeffects ctl status`. Then look for **Microphone (EasyPeasyEffects)**
(or the name you gave it) in the application's input list.

### "Microphone not found"

The selected microphone is unplugged or was renamed. Plug it back in (it is
picked up again automatically) or choose another one under **Microphone**.

### My voice sounds robotic or cut

Lower **Strength** in noise suppression, set its **Voice threshold** to 0,
or lower the gate's **Threshold**. Watch the activity meters: they show
which effect is acting.

### Can it clean another app's sound (a call, a game)?

No, on purpose: EasyPeasyEffects only processes the microphone you pick.

### Does it use the CPU while nothing records?

The engine only processes audio while PipeWire runs its graph. Meters are
only computed for open windows.

### Logs

```sh
journalctl --user -u easypeasyeffects -f
RUST_LOG=debug easypeasyeffects daemon     # in a terminal, after `ctl quit`
```
