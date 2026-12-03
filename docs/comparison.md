# Why not EasyEffects?

| | EasyEffects | EasyPeasyEffects |
|---|---|---|
| Scope | Input **and** output effects | Microphone only |
| How it hooks in | Moves application streams onto its own devices | Reads one microphone, exposes one virtual microphone |
| Other apps' audio | Can be captured and processed | Never touched |
| Noise suppression | RNNoise / DeepFilterNet plugins | RNNoise built in (Rust) |
| Plugins | LSP, Calf, ZamAudio… | Seven built-in effects, no plugin |
| Toolkit | GTK 4 / Qt | libcosmic (COSMIC) |
| Control | GUI, presets | GUI, presets, `ctl` CLI and a JSON socket |

If you need output effects (headphone EQ, crossfeed…) or the LSP plugin
collection, use EasyEffects. If you only want a clean voice without anything
else changing on your desktop, EasyPeasyEffects is for you, and it pairs well
with [VeeMeeter](https://github.com/Kisakay/VeeMeeter) for routing.

## With VeeMeeter

VeeMeeter drives EasyPeasyEffects natively: tick **EasyPeasyEffects** in the
FX panel of a microphone strip (or `veemeeter ctl epe hi1 on`). VeeMeeter
starts EasyPeasyEffects, gives it that strip's microphone, and reads the
cleaned voice before its fader, effects and routes. While it does,
EasyPeasyEffects' window shows *Picked by VeeMeeter · …* and its microphone
picker is locked; everything else (effects, presets, bypass) stays editable
on both sides.
