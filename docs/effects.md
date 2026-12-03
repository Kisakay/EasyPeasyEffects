# Effects

All effects run inside the engine at 48 kHz (PipeWire resamples your
microphone if needed), allocation-free on the PipeWire real-time thread.

## Noise suppression

RNNoise, a neural network trained to keep voices and remove the rest: fans,
keyboard, hum, street noise. Built in (nnnoiseless), nothing to install.

| Setting | Range | Meaning |
|---|---|---|
| Strength | 0 – 100 % | Share of the denoised signal. Lower it if your voice sounds robotic. |
| Voice threshold | 0 – 95 % | Below this voice probability the microphone is muted. 0 = never. |

## Noise gate

Mutes (or lowers) the microphone between your sentences.

| Setting | Range | Meaning |
|---|---|---|
| Threshold | −80 – 0 dB | The gate opens above this level. |
| Reduction | −90 – 0 dB | How much quieter the microphone gets when the gate is closed. |
| Attack | 0.1 – 50 ms | How fast it opens. |
| Hold | 0 – 1000 ms | How long it stays open after you stop talking. |
| Release | 5 – 1000 ms | How fast it closes. |

## Equalizer

Up to 16 bands. Types: **low cut** and **high cut** (no gain), **low shelf**,
**peak** and **high shelf** (gain −24 … +24 dB). Frequency 20 Hz – 20 kHz,
Q 0.1 – 10. The default bands cut rumble below 80 Hz and leave room for
warmth (200 Hz), boxiness (1 kHz), presence (4 kHz) and air (8 kHz).

## Compressor

Evens out loud and quiet parts.

| Setting | Range |
|---|---|
| Threshold | −60 – 0 dB |
| Ratio | 1:1 – 20:1 |
| Knee | 0 – 24 dB |
| Attack | 0.1 – 200 ms |
| Release | 5 – 2000 ms |
| Makeup | 0 – 24 dB |

## Auto gain

Keeps your voice at the same loudness, whether you lean in or not.

| Setting | Range | Meaning |
|---|---|---|
| Target | −40 – −6 dB | Loudness to reach (RMS). |
| Max gain | 0 – 36 dB | Never boosts more than this. |
| Speed | 0.2 – 10 s | Time to correct a difference. |
| Silence below | −80 – −20 dB | Below this level the gain freezes (silence, breathing). |

## Pitch

Raises or lowers your voice by −12 … +12 semitones.

## Limiter

Never lets the signal clip: lookahead limiter, ceiling −12 … 0 dB, release
5 – 500 ms. Keep it last in the chain.

## Presets

| Preset | Chain |
|---|---|
| **Clean voice** (default) | noise suppression · gate (off) · equalizer · compressor · auto gain (off) · limiter |
| **Broadcast** | noise suppression · gate · equalizer (more presence) · stronger compressor · auto gain to −18 dB · limiter, all on |
| **Light** | noise suppression · limiter |
| **Flat** | nothing |

A preset keeps the effects and the two gains, never the devices.
